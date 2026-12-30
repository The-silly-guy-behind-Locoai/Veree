#!/bin/sh
# Does an installed `veree` work? Runs, proves and compiles
# examples/max_of.vr with a PATH that has the system's programs only, so
# the test fails if `veree` finds Z3 just because this machine has one.
#
#   packaging/smoke-test.sh /path/to/bin/veree [Z3]
#
# Z3 is for an installation that does not bring its own: the program that
# VEREE_Z3 names.
set -eu

veree=$1
case $veree in
    /*) ;;
    *) veree=$PWD/$veree ;;
esac
example=$(cd "$(dirname "$0")/.." && pwd)/examples/max_of.vr

PATH=/usr/bin:/bin
export PATH
unset VEREE_Z3 VEREE_DRIVER
if [ $# -gt 1 ]; then
    VEREE_Z3=$2
    export VEREE_Z3
elif command -v z3 >/dev/null; then
    echo "note: $(command -v z3) is on the PATH; the one beside veree must win"
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cp "$example" "$work/max_of.vr"
cd "$work"
# No answers from earlier runs: Z3 itself has to work.
VEREE_PROOF_CACHE=off
export VEREE_PROOF_CACHE

echo "== veree run"
"$veree" run max_of.vr | tee run.out
grep -q "max temperature: 27" run.out

echo "== veree prove"
"$veree" prove max_of.vr

echo "== veree prove, of a program that can fail"
printf 'fn half_of(x: i64, n: i64) -> i64: x / n\n\nfn main(): print(half_of(8, 2))\n' > wrong.vr
if "$veree" prove wrong.vr > prove.out 2>&1; then
    echo "error: a division by zero was called proved"
    exit 1
fi
cat prove.out
grep -q V0300 prove.out

echo "== veree build --target c"
"$veree" build --target c max_of.vr
./max_of > built.out
cmp run.out built.out

echo "== all passed"
