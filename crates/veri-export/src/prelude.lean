theorem veri_tmod_lt (a b : Int) (h : 0 < b) : Int.tmod a b < b :=
  Int.tmod_lt_of_pos a h

theorem veri_tmod_lt_neg (a b : Int) (h : b < 0) : Int.tmod a b < -b := by
  have := Int.tmod_lt_of_pos a (b := -b) (by omega)
  simpa [Int.tmod_neg] using this

theorem veri_tmod_nonneg (a b : Int) (h : 0 ≤ a) : 0 ≤ Int.tmod a b :=
  Int.tmod_nonneg b h

theorem veri_tmod_nonpos (a b : Int) (h : a ≤ 0) : Int.tmod a b ≤ 0 := by
  have := Int.tmod_nonneg b (a := -a) (by omega)
  rw [Int.neg_tmod] at this
  omega

theorem veri_product (p q r s : Int) (h₁ : p ≤ q) (h₂ : r ≤ s) :
    0 ≤ q * s - q * r - p * s + p * r := by
  have := Int.mul_nonneg (Int.sub_nonneg_of_le h₁) (Int.sub_nonneg_of_le h₂)
  simp only [Int.sub_mul, Int.mul_sub] at this
  omega

theorem veri_square (a : Int) : 0 ≤ a * a := by
  rcases Int.le_total 0 a with h | h
  · exact Int.mul_nonneg h h
  · have := Int.mul_nonneg (Int.neg_nonneg_of_nonpos h) (Int.neg_nonneg_of_nonpos h)
    simpa [Int.neg_mul_neg] using this

section VeriTactics
open Lean Elab Tactic Meta

/-- The pairs `a, b` of each `Int.tmod a b` and `Int.tdiv a b` in `e`. -/
partial def veriDivisions (e : Expr) (acc : Array (Expr × Expr)) : Array (Expr × Expr) :=
  let found := (e.isAppOfArity ``Int.tmod 2 || e.isAppOfArity ``Int.tdiv 2) && !e.hasLooseBVars
  let pair := (e.appFn!.appArg!, e.appArg!)
  let acc := if found && !acc.contains pair then acc.push pair else acc
  match e with
  | .app f a => veriDivisions a (veriDivisions f acc)
  | .lam _ t b _ => veriDivisions b (veriDivisions t acc)
  | .forallE _ t b _ => veriDivisions b (veriDivisions t acc)
  | .letE _ t v b _ => veriDivisions b (veriDivisions v (veriDivisions t acc))
  | .mdata _ b => veriDivisions b acc
  | .proj _ _ b => veriDivisions b acc
  | _ => acc

/-- Each `a` of a square `a * a` in `e`. -/
partial def veriSquares (e : Expr) (acc : Array Expr) : Array Expr :=
  let found := e.isAppOfArity ``HMul.hMul 6 && e.appFn!.appArg! == e.appArg! && !e.hasLooseBVars
  let acc := if found && !acc.contains e.appArg! then acc.push e.appArg! else acc
  match e with
  | .app f a => veriSquares a (veriSquares f acc)
  | .lam _ t b _ => veriSquares b (veriSquares t acc)
  | .forallE _ t b _ => veriSquares b (veriSquares t acc)
  | .letE _ t v b _ => veriSquares b (veriSquares v (veriSquares t acc))
  | .mdata _ b => veriSquares b acc
  | .proj _ _ b => veriSquares b acc
  | _ => acc

def veriAssert (pf : Expr) : TacticM Unit := do
  let t ← inferType pf
  liftMetaTactic fun g => do
    let g ← g.assert `veri_fact t pf
    let (_, g) ← g.intro1P
    return [g]

/-- A proof of `p` by `omega`, if it finds one. -/
def veriByOmega (p : Expr) : TacticM (Option Expr) := do
  let m ← mkFreshExprMVar p
  let saved ← saveState
  try
    let goals ← Tactic.run m.mvarId! (evalTactic (← `(tactic| omega)))
    if goals.isEmpty then
      return some (← instantiateMVars m)
    saved.restore
    return none
  catch _ =>
    saved.restore
    return none

/-- For each `Int.tmod a b` or `Int.tdiv a b` in the goal or a
hypothesis, how they make up `a`, and the bounds on `tmod a b` whose
condition `omega` proves; for each square, that it is not negative.
Only plain facts are added: `omega` splits cases on every implication. -/
elab "veri_facts" : tactic => withMainContext do
  let mut es := #[← getMainTarget]
  for h in ← getLCtx do
    if !h.isImplementationDetail then es := es.push h.type
  for (a, b) in es.foldl (fun acc e => veriDivisions e acc) #[] do
    veriAssert (← mkAppM ``Int.tdiv_mul_add_tmod #[a, b])
    for lemma in [``veri_tmod_lt, ``veri_tmod_lt_neg, ``veri_tmod_nonneg, ``veri_tmod_nonpos] do
      let f ← mkAppM lemma #[a, b]
      let .forallE _ p _ _ ← whnf (← inferType f) | continue
      if let some h ← veriByOmega p then
        veriAssert (mkApp f h)
  for a in es.foldl (fun acc e => veriSquares e acc) #[] do
    if (← inferType a) == mkConst ``Int then
      veriAssert (← mkAppM ``veri_square #[a])

/-- The proofs of `p ≤ q` that a proof `h` of `t` gives: itself, the
parts of a conjunction, `<` weakened. -/
partial def veriBounds (h t : Expr) : MetaM (Array Expr) := do
  let t ← whnfR t
  if t.isAppOfArity ``And 2 then
    let l ← veriBounds (← mkAppM ``And.left #[h]) t.appFn!.appArg!
    let r ← veriBounds (← mkAppM ``And.right #[h]) t.appArg!
    return l ++ r
  if t.isAppOfArity ``LE.le 4 && t.appFn!.appFn!.appFn!.appArg! == mkConst ``Int then
    return #[h]
  if t.isAppOfArity ``LT.lt 4 && t.appFn!.appFn!.appFn!.appArg! == mkConst ``Int then
    return #[← mkAppM ``Int.le_of_lt #[h]]
  return #[]

/-- For each two bounds `p ≤ q` and `r ≤ s` among the hypotheses, the
fact that `(q - p) * (s - r)` is not negative, multiplied out. -/
elab "veri_products" : tactic => withMainContext do
  let mut bounds := #[]
  for h in ← getLCtx do
    if !h.isImplementationDetail then
      bounds := bounds ++ (← veriBounds h.toExpr h.type)
  for i in [0:bounds.size] do
    for j in [i:bounds.size] do
      let ti ← inferType bounds[i]!
      let tj ← inferType bounds[j]!
      let (p, q) := (ti.appFn!.appArg!, ti.appArg!)
      let (r, s) := (tj.appFn!.appArg!, tj.appArg!)
      veriAssert (mkAppN (mkConst ``veri_product) #[p, q, r, s, bounds[i]!, bounds[j]!])

end VeriTactics

section VeriSpecs
open Lean Elab Tactic Meta

/-- Each application in `e`, of a constant to all its arguments, that has
no loose bound variables. -/
partial def veriApps (e : Expr) (acc : Array Expr) : Array Expr :=
  let acc := if e.isApp && e.getAppFn.isConst && !e.hasLooseBVars && !acc.contains e
    then acc.push e else acc
  match e with
  | .app f a => veriApps a (veriApps f acc)
  | .lam _ t b _ => veriApps b (veriApps t acc)
  | .forallE _ t b _ => veriApps b (veriApps t acc)
  | .letE _ t v b _ => veriApps b (veriApps v (veriApps t acc))
  | .mdata _ b => veriApps b acc
  | .proj _ _ b => veriApps b acc
  | _ => acc

/-- For each call `F a b ...` in the goal or a hypothesis of a function
with a lemma `F_spec` over the same parameters (a loop's helper), that
lemma for these arguments. -/
elab "veri_specs" : tactic => withMainContext do
  let mut es := #[← instantiateMVars (← getMainTarget)]
  for h in ← getLCtx do
    if !h.isImplementationDetail then es := es.push (← instantiateMVars h.type)
  let env ← getEnv
  for app in es.foldl (fun acc e => veriApps e acc) #[] do
    let .const n us := app.getAppFn | continue
    let spec := n.appendAfter "_spec"
    let some info := env.find? spec | continue
    let some def_ := env.find? n | continue
    let args := app.getAppArgs
    if (← forallTelescope def_.type fun xs _ => pure xs.size) != args.size then continue
    let pf := mkAppN (mkConst spec us) args
    try
      let t ← inferType pf
      if (← getLCtx).any (fun d => d.type == t) then continue
      veriAssert pf
    catch _ => pure ()

end VeriSpecs

/-- Every proof ends with this: split the `if`s, then linear arithmetic,
with the hypotheses simplified and the facts above added if needed;
failing that, `grind`, which also knows rings. -/
macro "veri_close" : tactic =>
  `(tactic| first
    | ((try dsimp only) <;> (repeat' split) <;> (try veri_facts) <;>
      first
      | omega
      | (simp_all (config := { zetaDelta := true }); done)
      | ((try simp_all (config := { zetaDelta := true })); veri_facts; omega)
      | ((try simp_all (config := { zetaDelta := true })); veri_products; veri_facts; omega))
    | grind (splits := 4) (ematch := 2) (gen := 2) (instances := 200))
