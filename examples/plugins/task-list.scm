; Extract open tasks from a Markdown checklist.
(plugin "task-list"
  (hook run (line)
    (if (and (>= (string-length line) 6)
             (or (string=? (substring line 0 6) "- [ ] ")
                 (string=? (substring line 0 6) "* [ ] ")))
        (substring line 6 (string-length line))
        #f)))
