; Floats by what is true of every one of them, not bit by bit: each is
; NaN, an infinity, or finite with a real value, and arithmetic is exact
; arithmetic, then rounding. `f!64` stands for the set of all doubles, so a
; fact about every `f!64` is one about every double. f!max is the largest
; double, f!eps half the distance from 1 to the next one, and f!eta half the
; smallest positive double.
(declare-sort f!64 0)
(define-fun f!p60 () Real 1152921504606846976.0)
(define-fun f!max () Real (* 9007199254740991.0 2048.0 f!p60 f!p60 f!p60 f!p60 f!p60 f!p60 f!p60 f!p60 f!p60 f!p60 f!p60 f!p60 f!p60 f!p60 f!p60 f!p60))
(define-fun f!eps () Real (/ 1.0 9007199254740992.0))
(define-fun f!eta () Real (/ 1.0 (* 36028797018963968.0 f!p60 f!p60 f!p60 f!p60 f!p60 f!p60 f!p60 f!p60 f!p60 f!p60 f!p60 f!p60 f!p60 f!p60 f!p60 f!p60 f!p60)))
(declare-fun f!fin (f!64) Bool)
(declare-fun f!val (f!64) Real)
(declare-const f!nan f!64)
(declare-const f!inf f!64)
(declare-const f!ninf f!64)
(assert (distinct f!nan f!inf f!ninf))
(assert (not (or (f!fin f!nan) (f!fin f!inf) (f!fin f!ninf))))
(assert (forall ((x f!64)) (! (or (f!fin x) (= x f!nan) (= x f!inf) (= x f!ninf)) :pattern ((f!fin x)))))
(assert (forall ((x f!64)) (! (=> (f!fin x) (<= (- f!max) (f!val x) f!max)) :pattern ((f!val x)))))
(define-fun f!leq ((x f!64) (y f!64)) Bool (and (not (= x f!nan)) (not (= y f!nan)) (or (= x f!ninf) (= y f!inf) (and (f!fin x) (f!fin y) (<= (f!val x) (f!val y))))))
(define-fun f!lt ((x f!64) (y f!64)) Bool (and (not (= x f!nan)) (not (= y f!nan)) (not (f!leq y x))))
(define-fun f!geq ((x f!64) (y f!64)) Bool (f!leq y x))
(define-fun f!gt ((x f!64) (y f!64)) Bool (f!lt y x))
(define-fun f!eq ((x f!64) (y f!64)) Bool (and (f!leq x y) (f!leq y x)))
(declare-fun f!neg (f!64) f!64)
(assert (forall ((x f!64)) (! (and (= (f!fin (f!neg x)) (f!fin x)) (=> (f!fin x) (= (f!val (f!neg x)) (- (f!val x)))) (= (= x f!nan) (= (f!neg x) f!nan)) (= (= x f!inf) (= (f!neg x) f!ninf)) (= (= x f!ninf) (= (f!neg x) f!inf))) :pattern ((f!neg x)))))
(declare-fun f!abs (f!64) f!64)
(assert (forall ((x f!64)) (! (and (= (f!fin (f!abs x)) (f!fin x)) (=> (f!fin x) (= (f!val (f!abs x)) (ite (<= 0.0 (f!val x)) (f!val x) (- (f!val x))))) (= (= x f!nan) (= (f!abs x) f!nan)) (= (or (= x f!inf) (= x f!ninf)) (= (f!abs x) f!inf))) :pattern ((f!abs x)))))
; The double nearest to a real number.
(declare-fun f!rnd (Real) f!64)
(assert (forall ((r Real)) (! (and (not (= (f!rnd r) f!nan)) (=> (<= 0.0 r) (not (= (f!rnd r) f!ninf))) (=> (<= r 0.0) (not (= (f!rnd r) f!inf))) (=> (<= (- f!max) r f!max) (f!fin (f!rnd r)))) :pattern ((f!rnd r)))))
(assert (forall ((r Real)) (! (=> (f!fin (f!rnd r)) (ite (<= 0.0 r) (and (<= 0.0 (f!val (f!rnd r))) (<= (- r (* r f!eps) f!eta) (f!val (f!rnd r)) (+ r (* r f!eps) f!eta))) (and (<= (f!val (f!rnd r)) 0.0) (<= (- (+ r (* r f!eps)) f!eta) (f!val (f!rnd r)) (+ (- r (* r f!eps)) f!eta))))) :pattern ((f!rnd r)))))
; Rounding goes past no double.
(assert (forall ((r Real) (x f!64)) (! (=> (f!fin x) (and (=> (<= r (f!val x)) (f!leq (f!rnd r) x)) (=> (<= (f!val x) r) (f!leq x (f!rnd r))))) :pattern ((f!rnd r) (f!val x)))))
(declare-fun f!add (f!64 f!64) f!64)
(assert (forall ((x f!64) (y f!64)) (! (=> (and (f!fin x) (f!fin y)) (f!eq (f!add x y) (f!rnd (+ (f!val x) (f!val y))))) :pattern ((f!add x y)))))
; Twice a double is a double, so a sum lies between twice its operands.
(assert (forall ((x f!64) (y f!64)) (! (=> (and (f!fin x) (f!fin y) (<= (- f!max) (* 2.0 (f!val x)) f!max) (<= (- f!max) (* 2.0 (f!val y)) f!max)) (and (f!fin (f!add x y)) (ite (<= (f!val x) (f!val y)) (<= (* 2.0 (f!val x)) (f!val (f!add x y)) (* 2.0 (f!val y))) (<= (* 2.0 (f!val y)) (f!val (f!add x y)) (* 2.0 (f!val x)))))) :pattern ((f!add x y)))))
(define-fun f!sub ((x f!64) (y f!64)) f!64 (f!add x (f!neg y)))
(declare-fun f!mul (f!64 f!64) f!64)
(assert (forall ((x f!64) (y f!64)) (! (=> (and (f!fin x) (f!fin y)) (f!eq (f!mul x y) (f!rnd (* (f!val x) (f!val y))))) :pattern ((f!mul x y)))))
(declare-fun f!div (f!64 f!64) f!64)
(assert (forall ((x f!64) (y f!64)) (! (=> (and (f!fin x) (f!fin y) (not (= (f!val y) 0.0))) (f!eq (f!div x y) (f!rnd (/ (f!val x) (f!val y))))) :pattern ((f!div x y)))))
