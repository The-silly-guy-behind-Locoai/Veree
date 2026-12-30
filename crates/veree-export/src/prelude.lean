-- Lean's limit on the work of one proof, five times its default.
set_option maxHeartbeats 1000000

theorem veree_tmod_lt (a b : Int) (h : 0 < b) : Int.tmod a b < b :=
  Int.tmod_lt_of_pos a h

theorem veree_tmod_lt_neg (a b : Int) (h : b < 0) : Int.tmod a b < -b := by
  have := Int.tmod_lt_of_pos a (b := -b) (by omega)
  simpa [Int.tmod_neg] using this

theorem veree_tmod_nonneg (a b : Int) (h : 0 ≤ a) : 0 ≤ Int.tmod a b :=
  Int.tmod_nonneg b h

theorem veree_tmod_nonpos (a b : Int) (h : a ≤ 0) : Int.tmod a b ≤ 0 := by
  have := Int.tmod_nonneg b (a := -a) (by omega)
  rw [Int.neg_tmod] at this
  omega

theorem veree_tmod_gt (a b : Int) (h : 0 < b) : -b < Int.tmod a b := by
  have := Int.tmod_lt_of_pos (-a) h
  rw [Int.neg_tmod] at this
  omega

theorem veree_tmod_gt_neg (a b : Int) (h : b < 0) : b < Int.tmod a b := by
  have := Int.tmod_lt_of_pos (-a) (b := -b) (by omega)
  simp only [Int.neg_tmod, Int.tmod_neg] at this
  omega

theorem veree_product (p q r s : Int) (h₁ : p ≤ q) (h₂ : r ≤ s) :
    0 ≤ q * s - q * r - p * s + p * r := by
  have := Int.mul_nonneg (Int.sub_nonneg_of_le h₁) (Int.sub_nonneg_of_le h₂)
  simp only [Int.sub_mul, Int.mul_sub] at this
  omega

theorem veree_not_lt (a b : Int) (h : ¬a < b) : b ≤ a := by omega

theorem veree_not_le (a b : Int) (h : ¬a ≤ b) : b ≤ a := by omega

theorem veree_square (a : Int) : 0 ≤ a * a := by
  rcases Int.le_total 0 a with h | h
  · exact Int.mul_nonneg h h
  · have := Int.mul_nonneg (Int.neg_nonneg_of_nonpos h) (Int.neg_nonneg_of_nonpos h)
    simpa [Int.neg_mul_neg] using this

theorem veree_get_set {α : Type} [Inhabited α] (l : List α) (m n : Nat) (v : α) :
    (l.set m v)[n]! = if m = n ∧ m < l.length then v else l[n]! := by
  simp only [List.getElem!_eq_getElem?_getD, List.getElem?_set]
  by_cases h : m = n
  · subst h
    by_cases h2 : m < l.length <;> simp [h2]
  · simp [h]

theorem veree_get_push {α : Type} [Inhabited α] (l : List α) (v : α) (n : Nat) :
    (l ++ [v])[n]! = if n = l.length then v else l[n]! := by
  simp only [List.getElem!_eq_getElem?_getD]
  rcases Nat.lt_trichotomy n l.length with h | h | h
  · simp [List.getElem?_append_left h, Nat.ne_of_lt h]
  · subst h; simp
  · have h1 : (l ++ [v])[n]? = none := by simp; omega
    have h2 : l[n]? = none := by simp; omega
    simp [h1, h2, Nat.ne_of_gt h]

theorem veree_get_cons {α : Type} [Inhabited α] (a : α) (l : List α) (n : Nat) :
    (a :: l)[n]! = if n = 0 then a else l[n - 1]! := by
  cases n <;> simp

theorem veree_get_nil {α : Type} [Inhabited α] (n : Nat) : ([] : List α)[n]! = default := by
  simp

/-- The bytes of the text of a number, as interpolation writes it. -/
def veree_int_text (n : Int) : List Int :=
  let digits := (Nat.toDigits 10 n.natAbs).map (fun c => (c.toNat : Int))
  if n < 0 then 45 :: digits else digits

/-- The bytes of `true` and `false`. -/
def veree_bool_text (b : Bool) : List Int :=
  if b then [116, 114, 117, 101] else [102, 97, 108, 115, 101]

theorem veree_int_text_spec (n : Int) : 1 ≤ ((veree_int_text n).length : Int) := by
  have := Nat.length_toDigits_pos (b := 10) (n := n.natAbs)
  simp only [veree_int_text]
  split <;> simp <;> omega

theorem veree_bool_text_spec (b : Bool) :
    4 ≤ ((veree_bool_text b).length : Int) ∧ ((veree_bool_text b).length : Int) ≤ 5 := by
  cases b <;> simp [veree_bool_text]

theorem veree_mod_step (a b d : Int) (h₁ : Int.tmod b d = 0) (h₂ : Int.tmod (Int.tmod a b) d = 0) :
    Int.tmod a d = 0 := by
  have h₃ := Int.dvd_of_tmod_eq_zero h₁
  have h₄ := Int.dvd_of_tmod_eq_zero h₂
  apply Int.tmod_eq_zero_of_dvd
  rw [← Int.tdiv_mul_add_tmod a b]
  exact Int.dvd_add (Int.dvd_trans h₃ (Int.dvd_mul_left _ _)) h₄

section VereeTactics
open Lean Elab Tactic Meta

/-- The pairs `a, b` of each `Int.tmod a b` and `Int.tdiv a b` in `e`. -/
partial def vereeDivisions (e : Expr) (acc : Array (Expr × Expr)) : Array (Expr × Expr) :=
  let found := (e.isAppOfArity ``Int.tmod 2 || e.isAppOfArity ``Int.tdiv 2) && !e.hasLooseBVars
  let pair := (e.appFn!.appArg!, e.appArg!)
  let acc := if found && !acc.contains pair then acc.push pair else acc
  match e with
  | .app f a => vereeDivisions a (vereeDivisions f acc)
  | .lam _ t b _ => vereeDivisions b (vereeDivisions t acc)
  | .forallE _ t b _ => vereeDivisions b (vereeDivisions t acc)
  | .letE _ t v b _ => vereeDivisions b (vereeDivisions v (vereeDivisions t acc))
  | .mdata _ b => vereeDivisions b acc
  | .proj _ _ b => vereeDivisions b acc
  | _ => acc

/-- Each `a` of a square `a * a` in `e`. -/
partial def vereeSquares (e : Expr) (acc : Array Expr) : Array Expr :=
  let found := e.isAppOfArity ``HMul.hMul 6 && e.appFn!.appArg! == e.appArg! && !e.hasLooseBVars
  let acc := if found && !acc.contains e.appArg! then acc.push e.appArg! else acc
  match e with
  | .app f a => vereeSquares a (vereeSquares f acc)
  | .lam _ t b _ => vereeSquares b (vereeSquares t acc)
  | .forallE _ t b _ => vereeSquares b (vereeSquares t acc)
  | .letE _ t v b _ => vereeSquares b (vereeSquares v (vereeSquares t acc))
  | .mdata _ b => vereeSquares b acc
  | .proj _ _ b => vereeSquares b acc
  | _ => acc

def vereeAssert (pf : Expr) : TacticM Unit := do
  let t ← inferType pf
  liftMetaTactic fun g => do
    let g ← g.assert `veree_fact t pf
    let (_, g) ← g.intro1P
    return [g]

/-- A proof of `p` by `omega`, if it finds one. -/
def vereeByOmega (p : Expr) : TacticM (Option Expr) := do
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
condition `omega` proves, and for `tmod (tmod a b) d` that a `d` dividing
both `b` and it divides `a`; for each square, that it is not negative.
Only plain facts are added: `omega` splits cases on every implication. -/
elab "veree_facts" : tactic => withMainContext do
  let mut es := #[← getMainTarget]
  for h in ← getLCtx do
    if !h.isImplementationDetail then es := es.push h.type
  for (a, b) in es.foldl (fun acc e => vereeDivisions e acc) #[] do
    vereeAssert (← mkAppM ``Int.tdiv_mul_add_tmod #[a, b])
    for lemma in [``veree_tmod_lt, ``veree_tmod_lt_neg, ``veree_tmod_gt, ``veree_tmod_gt_neg,
        ``veree_tmod_nonneg, ``veree_tmod_nonpos] do
      let f ← mkAppM lemma #[a, b]
      let .forallE _ p _ _ ← whnf (← inferType f) | continue
      if let some h ← vereeByOmega p then
        vereeAssert (mkApp f h)
    if a.isAppOfArity ``Int.tmod 2 then
      vereeAssert (← mkAppM ``veree_mod_step #[a.appFn!.appArg!, a.appArg!, b])
  for a in es.foldl (fun acc e => vereeSquares e acc) #[] do
    if (← inferType a) == mkConst ``Int then
      vereeAssert (← mkAppM ``veree_square #[a])

/-- The bounds `p ≤ q` that a proof `h` of `t` gives, as `(p, q, proof)`:
itself, the parts of a conjunction, `<` weakened, `¬` turned around. -/
partial def vereeBounds (h t : Expr) : MetaM (Array (Expr × Expr × Expr)) := do
  let t ← whnfR t
  let ints (e : Expr) (r : Name) := e.isAppOfArity r 4 && e.getArg! 0 == mkConst ``Int
  if t.isAppOfArity ``And 2 then
    let l ← vereeBounds (← mkAppM ``And.left #[h]) t.appFn!.appArg!
    let r ← vereeBounds (← mkAppM ``And.right #[h]) t.appArg!
    return l ++ r
  if ints t ``LE.le then
    return #[(t.getArg! 2, t.getArg! 3, h)]
  if ints t ``LT.lt then
    return #[(t.getArg! 2, t.getArg! 3, ← mkAppM ``Int.le_of_lt #[h])]
  if t.isAppOfArity ``Not 1 then
    let n ← whnfR t.appArg!
    if ints n ``LT.lt then
      return #[(n.getArg! 3, n.getArg! 2, mkApp3 (mkConst ``veree_not_lt) (n.getArg! 2) (n.getArg! 3) h)]
    if ints n ``LE.le then
      return #[(n.getArg! 3, n.getArg! 2, mkApp3 (mkConst ``veree_not_le) (n.getArg! 2) (n.getArg! 3) h)]
  return #[]

/-- For each two bounds `p ≤ q` and `r ≤ s` among the hypotheses, the
fact that `(q - p) * (s - r)` is not negative, multiplied out. -/
elab "veree_products" : tactic => withMainContext do
  let mut bounds := #[]
  for h in ← getLCtx do
    if !h.isImplementationDetail then
      bounds := bounds ++ (← vereeBounds h.toExpr (← instantiateMVars h.type))
  for i in [0:bounds.size] do
    for j in [i:bounds.size] do
      let (p, q, h₁) := bounds[i]!
      let (r, s, h₂) := bounds[j]!
      vereeAssert (mkAppN (mkConst ``veree_product) #[p, q, r, s, h₁, h₂])

end VereeTactics

section VereeSpecs
open Lean Elab Tactic Meta

/-- Each application in `e`, of a constant to all its arguments, that has
no loose bound variables. -/
partial def vereeApps (e : Expr) (acc : Array Expr) : Array Expr :=
  let acc := if e.isApp && e.getAppFn.isConst && !e.hasLooseBVars && !acc.contains e
    then acc.push e else acc
  match e with
  | .app f a => vereeApps a (vereeApps f acc)
  | .lam _ t b _ => vereeApps b (vereeApps t acc)
  | .forallE _ t b _ => vereeApps b (vereeApps t acc)
  | .letE _ t v b _ => vereeApps b (vereeApps v (vereeApps t acc))
  | .mdata _ b => vereeApps b acc
  | .proj _ _ b => vereeApps b acc
  | _ => acc

/-- For each call `F a b ...` in the goal or a hypothesis of a function
with a lemma `F_spec` over the same parameters (a loop's helper, the text
of a number), that lemma for these arguments. -/
elab "veree_specs" : tactic => withMainContext do
  let mut es := #[← instantiateMVars (← getMainTarget)]
  for h in ← getLCtx do
    if !h.isImplementationDetail then es := es.push (← instantiateMVars h.type)
  let env ← getEnv
  for app in es.foldl (fun acc e => vereeApps e acc) #[] do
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
      vereeAssert pf
    catch _ => pure ()

end VereeSpecs

section VereeLists
open Lean Elab Tactic Meta

/-- The proofs of `∀ i : Int, p i` that a proof `h` of `t` gives: itself
or the parts of a conjunction. -/
partial def vereeForalls (h t : Expr) : MetaM (Array Expr) := do
  let t ← whnfR t
  if t.isAppOfArity ``And 2 then
    let l ← vereeForalls (← mkAppM ``And.left #[h]) t.appFn!.appArg!
    let r ← vereeForalls (← mkAppM ``And.right #[h]) t.appArg!
    return l ++ r
  if t.isForall && t.bindingDomain! == mkConst ``Int && t.bindingBody!.hasLooseBVar 0 then
    return #[h]
  return #[]

/-- Each `i` of an index `Int.toNat i` in `e`. -/
partial def vereeIndexes (e : Expr) (acc : Array Expr) : Array Expr :=
  let found := e.isAppOfArity ``Int.toNat 1 && !e.hasLooseBVars
  let acc := if found && !acc.contains e.appArg! then acc.push e.appArg! else acc
  match e with
  | .app f a => vereeIndexes a (vereeIndexes f acc)
  | .lam _ t b _ => vereeIndexes b (vereeIndexes t acc)
  | .forallE _ t b _ => vereeIndexes b (vereeIndexes t acc)
  | .letE _ t v b _ => vereeIndexes b (vereeIndexes v (vereeIndexes t acc))
  | .mdata _ b => vereeIndexes b acc
  | .proj _ _ b => vereeIndexes b acc
  | _ => acc

/-- Each hypothesis `∀ i : Int, p i` at each index the goal or a
hypothesis reads a list at. -/
elab "veree_instances" : tactic => withMainContext do
  let mut es := #[← instantiateMVars (← getMainTarget)]
  let mut alls := #[]
  for h in ← getLCtx do
    if !h.isImplementationDetail then
      let t ← instantiateMVars h.type
      es := es.push t
      alls := alls ++ (← vereeForalls h.toExpr t)
  let at_ := es.foldl (fun acc e => vereeIndexes e acc) #[]
  for h in alls do
    for i in at_ do vereeAssert (mkApp h i)

/-- Take apart one `if` of a loop's step: an equation
`(if c then x else y) = z`, or a local that stands for such an `if`,
which is then written out. -/
elab "veree_split_step" : tactic => withMainContext do
  let isIf (e : Expr) := e.isAppOf ``ite || e.isAppOf ``dite
  for h in (← getLCtx).decls.toList.reverse.filterMap id do
    if h.isImplementationDetail then continue
    if let some v := h.value? then
      let v ← instantiateMVars v
      unless isIf v do continue
      let (yes, no) ← (← getMainGoal).byCases (v.getArg! 1) `veree_if
      let mut rest := []
      let c := mkIdent `veree_if
      for (s, dep, plain) in [(yes, ``dif_pos, ``if_pos), (no, ``dif_neg, ``if_neg)] do
        -- Not `simp [veree_if]`, which would make the condition itself `True`.
        let gs ← Tactic.run s.mvarId (evalTactic (← `(tactic|
          simp (config := { zetaDelta := true }) only
            [$(mkIdent dep):ident $c, $(mkIdent plain):ident $c] at *)))
        for g in gs do
          let some d := (← g.getDecl).lctx.findFromUserName? h.userName | rest := rest ++ [g]; continue
          rest := rest ++ [← g.tryClear d.fvarId]
      replaceMainGoal rest
      return
    let t ← instantiateMVars h.type
    let some (_, l, _) := t.eq? | continue
    unless isIf l do continue
    let some gs ← splitLocalDecl? (← getMainGoal) h.fvarId | continue
    replaceMainGoal gs
    return
  throwError "no step to split"

/-- Use a hypothesis `p → ... → q` whose conclusion `q` is the goal (the
induction hypothesis of a loop's lemma), and prove its conditions. -/
elab "veree_step" : tactic => withMainContext do
  let goal ← instantiateMVars (← getMainTarget)
  for h in (← getLCtx).decls.toList.reverse.filterMap id do
    if h.isImplementationDetail then continue
    let t ← instantiateMVars h.type
    unless t.isArrow do continue
    let saved ← saveState
    let (_, _, q) ← forallMetaTelescopeReducing t
    if !q.isFalse && (← withReducible (isDefEq q goal)) then
      saved.restore
      replaceMainGoal (← (← getMainGoal).apply h.toExpr)
      return
    saved.restore
  throwError "no hypothesis gives the goal"

end VereeLists

/-- Reads of a changed or written-out list as reads of its parts, and
lengths. -/
macro "veree_simp_lists" : tactic =>
  `(tactic| (try simp (config := { zetaDelta := true }) only [veree_get_set, veree_get_push,
    veree_get_cons, veree_get_nil, Int.default_eq_zero, List.length_set, List.length_append,
    List.length_cons, List.length_nil] at *))

/-- A goal without loops left in it: apart into its parts, every `∀` at
the indexes read, and the `if`s split. -/
macro "veree_parts" : tactic =>
  `(tactic| (
    (repeat' first | apply And.intro | intro _)
    all_goals veree_instances
    all_goals veree_simp_lists
    all_goals (repeat' split)
    all_goals veree_simp_lists
    all_goals (try veree_facts)))

/-- Linear arithmetic, with the hypotheses simplified if needed. -/
macro "veree_linear" : tactic =>
  `(tactic| first | trivial | omega | (simp_all; done) | (simp_all; omega))

/-- Products multiplied out, their factors in one order. -/
macro "veree_expand" : tactic =>
  `(tactic| simp only [Int.add_mul, Int.sub_mul, Int.mul_add, Int.mul_sub, Int.one_mul,
    Int.mul_one, Int.mul_comm, Int.mul_left_comm, Int.mul_assoc] at *)

section VereeUse
open Lean Elab Tactic Meta

/-- Prove the conditions of each fact `p → q` that linear arithmetic can
(the lemmas of loops, one loop's result being the next one's start), and
keep `q`. -/
elab "veree_use" : tactic => do
  let mut again := true
  let mut fuel := 100
  while again && fuel > 0 do
    again := false
    fuel := fuel - 1
    let next ← withMainContext do
      for h in (← getLCtx).decls.toList.filterMap id do
        if h.isImplementationDetail || h.userName.eraseMacroScopes != `veree_fact then continue
        let t ← instantiateMVars h.type
        unless t.isArrow do continue
        let m ← mkFreshExprMVar t.bindingDomain!
        let saved ← saveState
        try
          let goals ← Tactic.run m.mvarId! (evalTactic (← `(tactic| (veree_parts; all_goals veree_linear))))
          if goals.isEmpty then
            return some (h.fvarId, mkApp h.toExpr (← instantiateMVars m))
          saved.restore
        catch _ => saved.restore
      return none
    if let some (old, pf) := next then
      withMainContext (vereeAssert pf)
      liftMetaTactic fun g => return [← g.tryClear old]
      again := true

end VereeUse

/-- For loops over lists: the step's `if`s apart, then the induction
hypothesis, or the lemmas of the loops run before, and arithmetic. -/
macro "veree_lists" : tactic =>
  `(tactic| (
    (try dsimp only)
    (repeat' veree_split_step)
    all_goals (try simp only [Prod.mk.injEq] at *)
    all_goals (try (repeat cases ‹_ ∧ _›))
    all_goals (try subst_vars)
    all_goals (try (veree_step <;> try assumption))
    all_goals veree_simp_lists
    all_goals veree_specs
    all_goals veree_use
    all_goals veree_parts
    all_goals first
      | veree_linear
      | (veree_expand; omega)
      | (veree_products; veree_expand; omega)))

/-- Every proof ends with this: split the `if`s, then linear arithmetic,
with the hypotheses simplified and the facts above added if needed;
failing that, `grind`, which also knows rings, then the steps for lists. -/
macro "veree_close" : tactic =>
  `(tactic| first
    | ((try dsimp only) <;> (repeat' split) <;> (try veree_facts) <;>
      first
      | omega
      | (simp_all (config := { zetaDelta := true }); done)
      | ((try simp_all (config := { zetaDelta := true })); veree_facts; omega)
      | ((try simp_all (config := { zetaDelta := true })); veree_products; veree_facts; omega))
    | grind (splits := 4) (ematch := 2) (gen := 2) (instances := 200)
    | (veree_lists; done))
