(plugin "number-lines"
  (capability record-write)
  (hook run (line)
    (define (one-based n) (+ n 1))
    (string-append (-> line kaos/append one-based number->string) " " line)))
