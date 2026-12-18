; An agent can draft a work request. A person reviews and opens the run.
(plugin "work-requests"
  (setting prefix "Review this request and list next steps")
  (capability app)
  (page "Draft run" draft)
  (tool draft "Queue a proposed Kaos run for human review")
  (hook draft (request)
    (let ((prompt (string-append (kaos/setting "prefix") ": " request)))
      (kaos/app
        (string-append "{\"op\":\"run.start\",\"source\":"
          (kaos/json (kaos/say prompt)) "}")))))
