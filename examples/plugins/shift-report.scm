; Record completed jobs and request a summary only when there is new work.
(plugin "shift-report"
  (setting team "Operations")
  (capability state)
  (capability propose)
  (every 86400 report)
  (page "Record completion" on-complete)
  (hook on-complete (job)
    (let ((count (+ 1 (string->number (kaos/get "count" "0")))))
      (kaos/put "last" job)
      (kaos/put "count" (number->string count))))
  (hook report ()
    (let ((count (kaos/get "count" "0")))
      (if (string=? count "0") #f
        (begin
          (kaos/put "count" "0")
          (kaos/propose "reports"
            (string-append (kaos/setting "team") " completed " count
              " jobs. Last job: " (kaos/get "last" ""))))))))
