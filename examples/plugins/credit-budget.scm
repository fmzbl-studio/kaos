; All amounts in cents. Edit the two limits before installing.
(plugin "credit-budget"
  (hook gate-charge (charge remaining)
    (let ((floor-cents 200) (reserve-cents 1500))
      (cond ((< remaining floor-cents) "deny")
            ((< remaining reserve-cents) "plan")
            (else "allow")))))
