; One alert per incident, one recovery. Failures are counted per service.
(plugin "incident-desk"
  (capability state)
  (capability propose)
  (capability app)
  (setting threshold "3")
  (page "Record health check" on-health)
  (page "Inspect incident" status)
  (page "Request investigation" investigate)
  (tool status "Read the open incident alert ID for a service")
  (tool investigate "Draft a Kaos investigation of an open incident for human approval")
  (hook status (service)
    (let ((id (kaos/get (string-append "open/" service) "")))
      (if (string=? id "") "clear" id)))
  (hook investigate (service)
    (let ((id (kaos/get (string-append "open/" service) "")))
      (if (string=? id "") "No open incident"
          (let ((prompt (string-append "Draft a read-only diagnostic checklist for "
                                       service " incident " id)))
            (kaos/app (string-append "{\"op\":\"run.start\",\"source\":"
                         (kaos/json (kaos/say prompt)) "}"))))))
  (hook on-health (service result)
    (let ((limit (string->number (kaos/setting "threshold")))
          (open (string-append "open/" service))
          (count (string-append "count/" service)))
      (cond
        ((or (string=? service "") (not (integer? limit)) (< limit 1))
         "Enter a service and set a positive integer threshold")
        ((string=? result "ok")
         (kaos/put count "0")
         (let ((id (kaos/get open "")))
           (if (string=? id "") "healthy"
               (begin
                 (kaos/propose "on-call" (string-append "Recovered " service " incident " id))
                 (kaos/put open "")
                 "recovery queued"))))
        ((not (string=? result "fail")) "Use ok or fail")
        ((not (string=? (kaos/get open "") "")) "already open")
        (else
          (let ((n (+ 1 (string->number (kaos/get count "0")))))
            (kaos/put count (number->string n))
            (if (< n limit) (string-append "failure " (number->string n))
                (begin
                  (kaos/put open (kaos/propose "on-call"
                    (string-append service " failed " (number->string n) " checks")))
                  "alert queued"))))))))
