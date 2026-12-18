; Each edge is "consumer dependency". Breadth-first discovery gives one shortest
; explanation per affected target, even with cycles and duplicate edges.
(plugin "change-impact"
  (page "Trace affected packages" trace)
  (tool trace "Find transitive dependents. Supply one changed package and newline-separated consumer dependency pairs.")
  (hook trace (changed edges)
    (define (parse n)
      (let loop ((i 0) (start 0) (consumer #f) (out '()))
        (if (> i n) (reverse out)
            (let ((c (if (= i n) "\n" (substring edges i (+ i 1)))))
              (cond
                ((string=? c "\n")
                 (cond
                   ((and (not consumer) (= start i)) (loop (+ i 1) (+ i 1) #f out))
                   ((or (not consumer) (= start i)) #f)
                   (else (loop (+ i 1) (+ i 1) #f
                               (cons (list consumer (substring edges start i)) out)))))
                ((string=? c " ")
                 (and (not consumer) (> i start)
                      (loop (+ i 1) (+ i 1) (substring edges start i) out)))
                (else (loop (+ i 1) start consumer out)))))))
    (define (walk graph)
      (let bfs ((queue (list (list changed changed))) (seen (list changed)) (report ""))
        (if (null? queue) report
            (let ((node (car (car queue))) (path (list-ref (car queue) 1)))
              (let scan ((rest graph) (next '()) (known seen))
                (if (null? rest)
                    (bfs (append (cdr queue) (reverse next)) known
                         (if (string=? report "") path (string-append report "\n" path)))
                    (let ((user (car (car rest))) (dep (list-ref (car rest) 1)))
                      (if (and (string=? node dep) (not (member user known)))
                          (scan (cdr rest)
                                (cons (list user (string-append path " -> " user)) next)
                                (cons user known))
                          (scan (cdr rest) next known)))))))))
    (let ((graph (parse (string-length edges))))
      (cond ((string=? changed "") "Enter a changed package")
            ((not graph) "Expected one consumer dependency pair per line")
            (else (walk graph))))))
