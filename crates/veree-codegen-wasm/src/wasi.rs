//! Programs for WASI (preview 1): the module's host functions made of
//! system calls, so that it runs in any WASI runtime, with no JavaScript.
//!
//! What only computes is written in Veree (crates/veree-std/std/wasi_host.vr)
//! and compiled into the program first, by the same backend. The layer
//! under it is here, in the notation of asm.rs: it makes the calls and
//! turns C strings and buffers into Veree's values. A host function has the
//! index it has in every module until the end, when [`link`] points the
//! calls at the functions here and at the system's.

use crate::encode::{Func, Import, Module, Sig, Val};
use crate::{Ctx, host};
use asm::{Asm, Names};
use std::collections::HashMap;

mod asm;

/// The calls used, in the order of their indexes.
const CALLS: &[(&str, &[Val], bool)] = {
    use Val::{I32, I64};
    &[
        ("fd_write", &[I32, I32, I32, I32], true),
        ("fd_read", &[I32, I32, I32, I32], true),
        ("fd_close", &[I32], true),
        ("proc_exit", &[I32], false),
        ("args_sizes_get", &[I32, I32], true),
        ("args_get", &[I32, I32], true),
        ("environ_sizes_get", &[I32, I32], true),
        ("environ_get", &[I32, I32], true),
        ("clock_time_get", &[I32, I64, I32], true),
        ("random_get", &[I32, I32], true),
        ("fd_prestat_get", &[I32, I32], true),
        ("fd_prestat_dir_name", &[I32, I32, I32], true),
        (
            "path_open",
            &[I32, I32, I32, I32, I32, I64, I64, I32, I32],
            true,
        ),
    ]
};

/// Where the indexes of system calls start until [`link`].
const SYSTEM: u32 = 1_000_000;

/// The globals this layer has after those of every module: a buffer for
/// the system's results (64 bytes, then the input read ahead), where the
/// next byte of input is and how many there are, the state of the random
/// numbers and whether it is set, and the clock: 0 not known yet, 1 the
/// real one, 2 a fake one that shows `time`; then the secret for tables,
/// 0 until it is drawn.
pub(crate) const GLOBALS: [Val; 8] = {
    use Val::{I32, I64};
    [I32, I32, I32, I64, I32, I32, I64, I64]
};
const GLOBAL_NAMES: [&str; 14] = [
    "heap", "depth", "steps", "spec", "held", "pinned", "io", "pos", "have", "seed", "seeded",
    "clock", "time", "key",
];

/// Text the layer uses, by name.
const TEXTS: &[(&str, &str)] = &[
    ("nl", "\n"),
    ("at", "runtime error at "),
    ("colon", ": "),
    ("oom", "runtime error: out of memory\n"),
    ("host", "the WASI host"),
    ("read", "read"),
    ("write", "write"),
    ("seed", "VEREE_SEED"),
    ("clock", "VEREE_CLOCK"),
];

/// Every function: its name, parameters and result, other locals, code.
/// In the code, `$x` reads a local and `=x` sets it, `@g` and `=@g` do so
/// with a global, `#t` is a text, `f!` a call, and `veree:f` a call of a
/// function of the host module, after `enter` and before `leave`.
const LAYER: &[(&str, &str, &str, &str)] = &[
    (
        // The buffer lies below every region (regions.rs).
        "start",
        "",
        "",
        "8256 alloc! =@io",
    ),
    (
        "send",
        "fd p n > i",
        "w",
        "block loop $n eqz brif:1
           @io $p st:0  @io $n st:4
           $fd @io 1 @io 8 + fd_write! =w
           $w 6 eq brif:0
           $w if $w return end
           @io ld:8 =w  $p $w + =p  $n $w - =n
         br:0 end end 0",
    ),
    (
        "write_all",
        "fd p n",
        "",
        "$fd $p $n send! if 1 proc_exit! unreachable end",
    ),
    (
        "line",
        "fd s",
        "m",
        "@heap =m  $s #nl cat! =s
         $fd $s 4 + $s ld:0 write_all!  $m =@heap",
    ),
    ("print", "s", "", "1 $s line!"),
    ("eprint", "s", "", "2 $s line!"),
    (
        "trap",
        "loc msg",
        "",
        "2 #at $loc cat! #colon cat! $msg cat! line! 101 proc_exit!",
    ),
    (
        "oom",
        "",
        "",
        "2 #oom 4 + #oom ld:0 write_all! 101 proc_exit!",
    ),
    (
        "f64_text",
        "x:f > i",
        "d",
        "enter $x bits veree:float_text leave",
    ),
    (
        "f64_rem",
        "a:f b:f > f",
        "d",
        "enter $a bits $b bits veree:float_rem leave float",
    ),
    (
        "escape_html",
        "s > i",
        "d",
        "enter $s veree:escape_html leave",
    ),
    (
        "quote",
        "s shell > i",
        "d",
        "enter $s $shell veree:quoted leave",
    ),
    ("check_path", "s > i", "d", "enter $s veree:safe_path leave"),
    (
        // The number of an `Option[i64]`, and whether there is one.
        "some",
        "o out > i",
        "",
        "$o ld:0 eqz if 0 return end  $out $o ldL:8 stL:0  1",
    ),
    (
        "parse_i64",
        "s out > i",
        "d",
        "enter $s veree:parsed leave $out some!",
    ),
    (
        // Invalid UTF-8 becomes U+FFFD, as in the interpreter.
        "repair",
        "s > i",
        "d v n k r q from to",
        "enter $s veree:valid_parts leave =v
         $v ld:0 =n  $v ld:8 =v
         $n 2 eq if $s return end
         $s ld:0 3 * 4 + alloc! =r  $r 4 + =q
         block loop $k $n ge brif:1
           $k if $q 239 st8:0 $q 191 st8:1 $q 189 st8:2 $q 3 + =q end
           $v $k 3 shl + ld:0 =from  $v $k 3 shl + ld:8 =to
           $q $s 4 + $from + $to $from - copy
           $q $to $from - + =q  $k 2 + =k
         br:0 end end
         $r $q $r - 4 - st:0  $r",
    ),
    (
        // The next byte of input, or -1 at its end.
        "byte",
        " > i",
        "",
        "@pos @have ge if
           @io @io 64 + st:0  @io 8192 st:4
           0 =@pos  0 @io 1 @io 8 + fd_read! if:i 0 else @io ld:8 end =@have
           @have eqz if -1 return end
         end
         @io @pos + ld8:64  @pos 1 + =@pos",
    ),
    (
        "read_line",
        " > i",
        "b p n",
        "byte! =b  $b -1 eq if 0 return end
         8 alloc! =p
         block loop $b -1 eq brif:1  $b 10 eq brif:1
           $p $n + 4 + @heap ge if 8 alloc! drop end
           $p $n + $b st8:4  $n 1 + =n  byte! =b
         br:0 end end
         $b 10 eq if $n if $p $n + ld8:3 13 eq if $n 1 - =n end end end
         $p $n st:0  $p repair!",
    ),
    (
        // `n` C strings as an array of `Str`.
        "words",
        "n list > i",
        "a i c l s",
        "$n new_array! =a
         block loop $i $n ge brif:1
           $list $i 2 shl + ld:0 =c  0 =l
           block loop $c $l + ld8:0 eqz brif:1 $l 1 + =l br:0 end end
           $l 4 + alloc! =s  $s $l st:0  $s 4 + $c $l copy
           $a ld:8 $i 3 shl + $s repair! st:0
           $i 1 + =i
         br:0 end end $a",
    ),
    (
        "program_args",
        " > i",
        "n list",
        "@io 16 + @io 20 + args_sizes_get! drop  @io ld:16 =n
         $n eqz if 0 0 words! return end
         $n 2 shl alloc! =list
         $list @io ld:20 8 + alloc! args_get! drop
         $n 1 - $list 4 + words!",
    ),
    (
        "vars",
        " > i",
        "n list",
        "@io 16 + @io 20 + environ_sizes_get! drop  @io ld:16 =n
         $n 2 shl 8 + alloc! =list
         $list @io ld:20 8 + alloc! environ_get! drop
         $n $list words!",
    ),
    (
        "setting",
        "name out > i",
        "d m",
        "@heap =m  enter vars! $name veree:setting leave $out some!
         $m =@heap",
    ),
    (
        "random",
        "lo:l hi:l > l",
        "z:l",
        "@seeded eqz if
           #seed @io 16 + setting! eqz if @io 16 + 8 random_get! drop end
           @io ldL:16 =@seed  1 =@seeded
         end
         @seed -7046029254386353131L L+ =@seed  @seed =z
         $z $z 1073741824L Lu/ Lxor -4658895280553007687L L* =z
         $z $z 134217728L Lu/ Lxor -7723592293110705685L L* =z
         $z $z 2147483648L Lu/ Lxor =z
         $lo $z $hi $lo L- Lu% L+",
    ),
    (
        "now",
        " > l",
        "",
        "@clock eqz if #clock @io 16 + setting! 1 + =@clock  @io ldL:16 =@time end
         @clock 2 eq if @time @time 1L L+ =@time return end
         0 1000000L @io 16 + clock_time_get! drop
         @io ldL:16 1000000L Lu/",
    ),
    (
        "table_key",
        " > l",
        "",
        "@key 1L L< if
           #seed @io 16 + setting! if 1234567890123456789L =@key
           else @io 16 + 8 random_get! drop  @io ldL:16 4L Lu/ =@key end
         end @key",
    ),
    (
        "exit",
        "code:l loc",
        "d",
        "$code 0L L< $code 255L L> or if
           $loc enter $code veree:bad_exit leave trap! unreachable
         end
         $code wrap proc_exit!",
    ),
    (
        // The folders the program was given, by name.
        "folders",
        " > i",
        "n i a s l",
        "block loop $n 3 + @io 16 + fd_prestat_get! brif:1 $n 1 + =n br:0 end end
         $n new_array! =a
         block loop $i $n ge brif:1
           $i 3 + @io 16 + fd_prestat_get! drop  @io ld:20 =l
           $l 4 + alloc! =s  $s $l st:0
           $i 3 + $s 4 + $l fd_prestat_dir_name! drop
           $a ld:8 $i 3 shl + $s st:0
           $i 1 + =i
         br:0 end end $a",
    ),
    (
        // A file, or the error below zero. A path in no folder given is
        // one the program may not use (76).
        "open",
        "path how rights:l > i",
        "d at e",
        "enter folders! $path veree:place leave =at
         $at ldL:0 0L L< if -76 return end
         $at ld:0 3 +  1  $at ld:8 4 +  $at ld:8 ld:0  $how $rights 0L 0
         @io 16 + path_open! =e
         $e if 0 $e - return end  @io ld:16",
    ),
    (
        "result",
        "tag v > i",
        "r",
        "16 alloc! =r  $r $tag st:0  $r $v st:8  $r",
    ),
    (
        "failed",
        "verb path e > i",
        "d",
        "1 enter $verb $path $e extend veree:failure leave result!",
    ),
    (
        "read_file",
        "path > i",
        "fd p n e",
        "$path 0 2L open! =fd
         $fd 0 lt if #read $path 0 $fd - failed! return end
         8 alloc! =p
         block loop
           block loop $p $n + 4100 + @heap le brif:1 4096 alloc! drop br:0 end end
           @io $p $n + 4 + st:0  @io 4096 st:4
           $fd @io 1 @io 8 + fd_read! =e
           $e if $fd fd_close! drop #read $path $e failed! return end
           @io ld:8 eqz brif:1  $n @io ld:8 + =n
         br:0 end end
         $fd fd_close! drop  $p $n st:0  0 $p repair! result!",
    ),
    (
        "write_file",
        "path text > i",
        "fd e",
        "$path 9 64L open! =fd
         $fd 0 lt if #write $path 0 $fd - failed! return end
         $fd $text 4 + $text ld:0 send! =e  $fd fd_close! drop
         $e if #write $path $e failed! return end
         0 0 result!",
    ),
    // Refused before a module is made (veree-cli src/build.rs).
    ("run_program", "a b c > i", "", "unreachable"),
    ("exchange", "a b > i", "", "unreachable"),
    ("exchange_tls", "a b > i", "", "unreachable"),
    ("open_port", "a > i", "", "unreachable"),
    ("next_request", "a:l > i", "", "unreachable"),
    ("read_request", "a:l > i", "", "unreachable"),
    ("send_reply", "a:l b > i", "", "unreachable"),
    ("open_port_tls", "a b c > i", "", "unreachable"),
];

/// Which functions stand for the host's (by index), and the one to call
/// first.
pub struct Layer {
    pub host: Vec<u32>,
    pub start: u32,
}

/// Add the layer to `cx`, which holds the compiled host module.
pub(crate) fn build(cx: &mut Ctx) -> Layer {
    let mut calls: HashMap<String, u32> = HashMap::new();
    for (name, index) in cx.rt.helpers() {
        calls.insert(name.into(), index);
    }
    for (i, (name, ..)) in CALLS.iter().enumerate() {
        calls.insert((*name).into(), SYSTEM + i as u32);
    }
    for (i, f) in cx.prog.fns.iter().enumerate() {
        if let Some((wrapper, _)) = cx.user[i] {
            calls.insert(format!("veree:{}", f.name), wrapper);
        }
    }
    for (name, ..) in LAYER {
        let index = cx.reserve();
        calls.insert((*name).into(), index);
    }
    let texts = TEXTS
        .iter()
        .map(|(name, text)| (*name, cx.str(text)))
        .collect();
    let names = Names {
        calls,
        texts,
        globals: &GLOBAL_NAMES,
    };
    for (name, sig, locals, code) in LAYER {
        let f = Asm::new(&names, sig, locals).function(code);
        cx.define(names.calls[*name], f);
    }
    let host = crate::host_imports()
        .iter()
        .map(|i| names.calls[i.name])
        .collect();
    Layer {
        host,
        start: names.calls["start"],
    }
}

/// Point every call at a function of the module or of the system, and
/// take the host out of the imports.
pub(crate) fn link(m: &mut Module, layer: &Layer) {
    m.imports = CALLS
        .iter()
        .map(|(name, params, result)| Import {
            module: "wasi_snapshot_preview1",
            name,
            sig: Sig::new(params, if *result { &[Val::I32] } else { &[] }),
        })
        .collect();
    let count = CALLS.len() as u32;
    let place = |f: u32| {
        if f >= SYSTEM {
            return f - SYSTEM;
        }
        let own = layer.host.get(f as usize).copied().unwrap_or(f);
        own - host::COUNT + count
    };
    for Func { code, .. } in &mut m.funcs {
        code.bytes = asm::renumber(&code.bytes, place);
    }
    for (_, f) in &mut m.exports {
        *f = place(*f);
    }
    m.globals.extend(GLOBALS.iter().map(|v| (*v, 0)));
}
