//! `match` as a chain of tag tests, each arm binding the fields it names;
//! the bindings of a new value own its parts and are freed with the arm
//! (drops.rs).

use crate::FnGen;
use crate::counts::How;
use veree_ast::tast::*;

impl FnGen<'_> {
    pub(crate) fn match_arms(&mut self, scrutinee: TExprId, arms: &[TArm], dest: Option<&str>) {
        let sty = self.prog.expr(scrutinee).ty.clone();
        // The bindings of a new value own its parts; those of a local are
        // part of it (veree-check ownership/flow.rs).
        let owns_parts =
            crate::drops::fresh(self.prog, scrutinee) || self.prog.moved.contains_key(&scrutinee);
        let bodies: Vec<TExprId> = arms.iter().map(|a| a.body).collect();
        let defers = !owns_parts && self.alias_defers(scrutinee, &bodies);
        self.watch(&[scrutinee]);
        let value = self.expr(scrutinee);
        let s = self.bind(&sty, &value);
        // A counted value's strings are kept by who holds it.
        let owns_parts = owns_parts && self.dropped(&sty);
        for (i, arm) in arms.iter().enumerate() {
            let last = i + 1 == arms.len();
            let opener = match (&arm.pattern, i, last) {
                (_, 0, true) | (TPattern::Wildcard, _, _) => {
                    if i == 0 {
                        "{".to_string()
                    } else {
                        "} else {".to_string()
                    }
                }
                (TPattern::Tag { tag, .. }, 0, false) => format!("if ({s}.tag == {tag}) {{"),
                (TPattern::Tag { tag, .. }, _, false) => {
                    format!("}} else if ({s}.tag == {tag}) {{")
                }
                (TPattern::Tag { .. }, _, true) => "} else {".to_string(),
            };
            self.line(&opener);
            self.indent += 1;
            if defers {
                self.open_deferring();
            } else {
                self.open_scope(false);
            }
            if let TPattern::Tag { tag, bindings } = &arm.pattern {
                for (field, local) in bindings {
                    let source = self.variant_field(&sty, &s, *tag, *field);
                    let ty = self.f.locals[local.0 as usize].ty.clone();
                    let name = self.local(*local);
                    let line = format!("{} {name} = {source}; (void){name};", self.cty(&ty));
                    self.line(&line);
                    if owns_parts {
                        self.own(*local);
                    } else if self.counts(&ty) {
                        self.count(&ty, &name, How::Keep);
                        self.own(*local);
                    } else if defers {
                        self.shared.push(*local);
                    }
                }
                if owns_parts {
                    self.drop_unnamed(&sty, &s, *tag, bindings);
                }
            } else if owns_parts {
                self.drop_value(&sty, &s);
            }
            self.emit_into(arm.body, dest);
            let mut kept = Vec::new();
            if dest.is_some() {
                self.tail_locals(arm.body, &mut kept);
            }
            self.hold_dest(arm.body, dest);
            self.close_scope(&kept);
            self.indent -= 1;
        }
        self.line("}");
    }

    /// Free the parts of `s`, a value the `match` owns, that the arm for
    /// `tag` does not name.
    fn drop_unnamed(&mut self, sty: &Ty, s: &str, tag: u32, named: &[(u32, LocalId)]) {
        let fields: Vec<Ty> = match sty {
            Ty::Option(t) if tag == 1 => vec![(**t).clone()],
            Ty::Result(t, _) if tag == 0 => vec![(**t).clone()],
            Ty::Result(_, e) => vec![(**e).clone()],
            Ty::Sum(id) => match self.prog.type_def(*id) {
                TypeDef::Sum { variants, .. } => variants[tag as usize]
                    .fields
                    .iter()
                    .map(|f| f.ty.clone())
                    .collect(),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        };
        for (i, ty) in fields.iter().enumerate() {
            if !named.iter().any(|(f, _)| *f as usize == i) {
                let part = self.variant_field(sty, s, tag, i as u32);
                self.drop_value(ty, &part);
            }
        }
    }

    /// The C expression for field `field` of variant `tag` of `s`.
    pub(crate) fn variant_field(&self, sty: &Ty, s: &str, tag: u32, field: u32) -> String {
        match sty {
            Ty::Option(_) => format!("{s}.value"),
            Ty::Result(..) if tag == 0 => format!("{s}.ok"),
            Ty::Result(..) => format!("{s}.err"),
            Ty::Sum(id) => {
                let TypeDef::Sum { variants, .. } = self.prog.type_def(*id) else {
                    unreachable!("sum id")
                };
                let name = &variants[tag as usize].fields[field as usize].name;
                format!("{s}.u.v{tag}.f_{name}")
            }
            _ => unreachable!("match on a variant type"),
        }
    }
}
