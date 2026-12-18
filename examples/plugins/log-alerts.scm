; Pipe a log through this plugin. Return #f to drop a line.
(plugin "log-alerts"
  (hook run (line)
    (if (and (>= (string-length line) 6)
             (string=? (substring line 0 6) "ERROR "))
        (string-append "Investigate: " (substring line 6 (string-length line)))
        #f))
  (hook on-build (project result)
    (string-append project " build " result)))
