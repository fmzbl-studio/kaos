; Run once per invoice. Amounts are integer cents.
(plugin "invoice-review"
  (capability state)
  (capability propose)
  (capability rebis)
  (page "Submit invoice" submit)
  (page "Find request" lookup)
  (tool lookup "Look up a review request ID by invoice reference")
  (hook lookup (reference) (kaos/get reference "unknown"))
  (hook submit (reference cents)
    (define (queue amount)
      (let ((total (kaos/rebis "(= x (&) |(+ x 0)|)" amount)))
        (kaos/put reference
          (kaos/propose "accounting"
            (string-append "Invoice " reference " for " total " cents")))))
    (let ((existing (kaos/get reference ""))
          (amount (string->number cents)))
      (cond
        ((not (string=? existing "")) existing)
        ((or (not (integer? amount)) (<= amount 0)) "Invalid amount")
        (else (queue (number->string amount)))))))
