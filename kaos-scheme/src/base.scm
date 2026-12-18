; Portable surface forms for hooks. Keep tests independent of VM extensions.
(define-syntax and
  (syntax-rules ()
    ((and) #t)
    ((and x) x)
    ((and x y ...) (if x (and y ...) #f))))
(define-syntax or
  (syntax-rules ()
    ((or) #f)
    ((or x) x)
    ((or x y ...) ((lambda (result) (if result result (or y ...))) x))))
(define-syntax cond
  (syntax-rules (else)
    ((cond (else body ...)) (begin body ...))
    ((cond (test body ...) more ...) (if test (begin body ...) (cond more ...)))
    ((cond) #f)))

(define (vector->list v)
  (let loop ((i (vector-length v)) (tail '()))
    (if (= i 0) tail
        (loop (- i 1) (cons (vector-ref v (- i 1)) tail)))))
(define (map f xs)
  (if (null? xs) '() (cons (f (car xs)) (map f (cdr xs)))))
(define (filter keep? xs)
  (cond ((null? xs) '())
        ((keep? (car xs)) (cons (car xs) (filter keep? (cdr xs))))
        (else (filter keep? (cdr xs)))))

; Rebis-style routing. Each stage receives the preceding value exactly once.
(define-syntax ->
  (syntax-rules ()
    ((-> value) value)
    ((-> value stage rest ...) (-> (stage value) rest ...))))
