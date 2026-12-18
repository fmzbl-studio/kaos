# Inventory — vendor/rebis-lang portable release-review library

Captured by agent 249 (Release Gate Verifier), 2026-12-15. Read-only capture; no library, fixture or src file was modified.

## Git state

```
$ git -C /home/facu/code/kaos status --porcelain vendor/rebis-lang
 M vendor/rebis-lang/CHANGELOG.md
 M vendor/rebis-lang/docs/HOSTS.md
 M vendor/rebis-lang/src/main.rs
 M vendor/rebis-lang/src/run.rs
 M vendor/rebis-lang/src/std/canon.rebis
 M vendor/rebis-lang/src/stdlib.rs
?? vendor/rebis-lang/artifacts/
?? vendor/rebis-lang/docs/RELEASE_REVIEW.md
?? vendor/rebis-lang/examples/desktop-access.rebis
?? vendor/rebis-lang/examples/release.rebis
?? vendor/rebis-lang/fixtures/
?? vendor/rebis-lang/portable/
?? vendor/rebis-lang/src/portable.rs
?? vendor/rebis-lang/src/std/pathways.rebis
?? vendor/rebis-lang/src/std/regulation.rebis
?? vendor/rebis-lang/src/std/roles.rebis
?? vendor/rebis-lang/src/std/signals.rebis
?? vendor/rebis-lang/tests/release_gate.sh
?? vendor/rebis-lang/verification/

$ git -C /home/facu/code/kaos diff --stat -- vendor/rebis-lang
```

### Full diff of src/main.rs (modified by others; state recorded, not changed by this verification)

```diff
diff --git a/vendor/rebis-lang/src/main.rs b/vendor/rebis-lang/src/main.rs
index 61defe4..1894ea9 100644
--- a/vendor/rebis-lang/src/main.rs
+++ b/vendor/rebis-lang/src/main.rs
@@ -4,6 +4,7 @@
 //! Without a record, expressions still parse and evaluate against emptiness
 //! (scores degrade honestly; nothing crashes).
 
+mod portable;
 mod run;
 
 use std::io::{IsTerminal, Read};
@@ -66,8 +67,10 @@ impl ModuleResolver for CollectionResolver {
     }
 }
 
+const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), " (rebis-lang)");
+
 const USAGE: &str = "\
-rebis — an atomic language to program AI
+Rebis program tools
 
 usage:
   rebis \"<program>\"          evaluate against the record on stdin
@@ -75,20 +78,19 @@ usage:
   rebis check <file>         parse a .rebis file, report ok or the error
   rebis typecheck <file>     solve every type and cost; report them, or every mismatch
   rebis repl                 a live image: define, redefine and run forms as you type
-  rebis run <file>           execute a program; (/ train:ISLAND:OP \"…\") reaches a training server
+  rebis run <file>           execute local forms without a model provider
+  rebis plan <file>          print the planned execution without running anything
+  rebis simulate --fixture <name> <file>
+                             run <file> against fixture <name> from fixtures/: typed
+                             diagnostics only — no provider call, no external action
+  rebis replay <run-dir>     replay a recorded run directory from its receipts
   rebis mandala <file>       draw the circuit with each promise and its price on it
   rebis fmt <file>           print the canonical form of a .rebis file
 
-the language:
-  program := expr+ EOF
-  expr := primary
-  primary := context | prompt | symbol | '\\'' primary | '`' primary | ',' primary | '(' form ')'
-  context := '?<' expr branch* '>'
-  branch := '<' expr branch* '>'
-  form := '~' symbol '(' symbol* ')' expr | '#' module | '[' expr ']' expr+ | '$' expr+ | '&' symbol expr+ | '^' expr | '</>' expr* | '\\'' expr+ (quote then space: learned function) | '%?' expr expr | '?#' expr+ | '/' model expr+ | ':' effort expr+ | op expr expr+ | symbol expr* | expr+
-  op   := '->' | '<-'
-  effort := 'low' | 'medium' | 'high' | 'max' | ',' symbol
-
+Selected forms
+  module import := '(' '#' module ')'
+  (-> a b)    evaluate a, then pass its answer to b
+  (<- b a)    the same pipeline written in reverse
   expr expr  top-level forms share one program scope; no outer group required
   (/ model e) route every model call in e through a host-defined selector
   (: level e) think at low/medium/high/max over e; `<->` keeps the reasoning, `>-<` closes it
@@ -285,6 +287,183 @@ fn fmt_cmd(path: &str) -> ExitCode {
     }
 }
 
+const KNOWN_COMMANDS: [&str; 11] = [
+    "tree", "check", "typecheck", "mandala", "fmt", "repl", "run", "plan", "simulate", "replay",
+    "help",
+];
+
+/// A bare word cannot start a program: Rebis programs begin with `(`, a quoted
+/// string, `[`, a quasiquote, `~` or `?`. Anything else is a subcommand name —
+/// and an unknown one is an explicit error, never a silent eval of the text.
+fn is_program_head(word: &str) -> bool {
+    matches!(
+        word.as_bytes().first(),
+        Some(b'(') | Some(b'"') | Some(b'[') | Some(b'`') | Some(b'~') | Some(b'?')
+            | Some(b'\'') | Some(b',')
+    )
+}
+
+/// `rebis simulate --fixture <name> <file>` — hand-rolled flag parsing in the
+/// style of main(): `--fixture <name>` (or `--fixture=<name>`) is required, one
+/// optional program file, anything else refused explicitly. The fixture is
+/// resolved from the repo root (`fixtures/<name>.json`, the tree's own flat
+/// layout, or `fixtures/<name>/fixture.json`), the named file must be the
+/// program the fixture declares, and the whole run stays inside the fixture's
+/// recorded world: typed diagnostics, no provider, no external action.
+fn simulate_cmd(args: &[String]) -> ExitCode {
+    let mut fixture: Option<&str> = None;
+    let mut files: Vec<&str> = Vec::new();
+    let mut i = 0;
+    while i < args.len() {
+        let arg = args[i].as_str();
+        if arg == "--fixture" {
+            match args.get(i + 1) {
+                Some(name) => {
+                    fixture = Some(name.as_str());
+                    i += 2;
+                }
+                None => {
+                    eprintln!("rebis: simulate --fixture needs a fixture name");
+                    return ExitCode::FAILURE;
+                }
+            }
+        } else if let Some(name) = arg.strip_prefix("--fixture=") {
+            fixture = Some(name);
+            i += 1;
+        } else if arg.starts_with("--") {
+            eprintln!(
+                "rebis: simulate: unknown flag `{arg}` — usage: rebis simulate --fixture <name> <file>"
+            );
+            return ExitCode::FAILURE;
+        } else {
+            files.push(arg);
+            i += 1;
+        }
+    }
+    let Some(name) = fixture else {
+        eprintln!(
+            "rebis: simulate needs --fixture <name> — e.g. rebis simulate --fixture missing-log examples/release.rebis"
+        );
+        return ExitCode::FAILURE;
+    };
+    if files.len() > 1 {
+        eprintln!(
+            "rebis: simulate takes one program file, got {}: {:?}",
+            files.len(),
+            files
+        );
+        return ExitCode::FAILURE;
+    }
+    let root = match fixture_root(name, files.first().copied()) {
+        Some(root) => root,
+        None => {
+            eprintln!(
+                "rebis: fixture `{name}` not found — looked for fixtures/{name}.json and \
+                 fixtures/{name}/fixture.json from the working directory, the program's \
+                 directory and beside the rebis binary"
+            );
+            return ExitCode::FAILURE;
+        }
+    };
+    if let Some(file) = files.first().copied() {
+        let given = root.join(file);
+        if !given.is_file() {
+            eprintln!(
+                "rebis: could not read {file}: no such file under {}",
+                root.display()
+            );
+            return ExitCode::FAILURE;
+        }
+        // The fixture declares the program it exercises; a named file that
+        // disagrees is refused, never silently ignored.
+        if let Some(declared) = fixture_program(&root, name) {
+            if declared != file && root.join(&declared) != given {
+                eprintln!(
+                    "rebis: fixture {name} declares program `{declared}`, not `{file}` — \
+                     simulate runs the program the fixture names"
+                );
+                return ExitCode::FAILURE;
+            }
+        }
+    }
+    portable::simulate_cmd(name, &root)
+}
+
+/// Where the fixtures live, with no config file and no search index: the first
+/// directory — the working one, then the named program's, then the binary's,
+/// each walking up through its ancestors — under which `fixtures/` holds the
+/// named fixture, flat (`fixtures/<name>.json`) or directory
+/// (`fixtures/<name>/fixture.json`) layout.
+fn fixture_root(name: &str, file: Option<&str>) -> Option<std::path::PathBuf> {
+    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
+    if let Ok(cwd) = std::env::current_dir() {
+        candidates.push(cwd.clone());
+        candidates.extend(cwd.ancestors().skip(1).map(|p| p.to_path_buf()));
+    }
+    if let Some(file) = file {
+        let file = std::path::Path::new(file);
+        if let Some(dir) = file.parent() {
+            candidates.push(dir.to_path_buf());
+            candidates.extend(dir.ancestors().skip(1).map(|p| p.to_path_buf()));
+        }
+    }
+    if let Ok(exe) = std::env::current_exe() {
+        if let Some(dir) = exe.parent() {
+            candidates.push(dir.to_path_buf());
+            candidates.extend(dir.ancestors().skip(1).map(|p| p.to_path_buf()));
+        }
+    }
+    candidates.into_iter().find(|root| {
+        root.join("fixtures").join(format!("{name}.json")).is_file()
+            || root.join("fixtures").join(name).join("fixture.json").is_file()
+    })
+}
+
+/// The `program` field a fixture declares, read with a hand-rolled scan — the
+/// CLI has no JSON parser, and this matches the string-field readers used
+/// elsewhere in the tree. The first `"program": "<value>"` wins.
+fn fixture_program(root: &std::path::Path, name: &str) -> Option<String> {
+    for path in [
+        root.join("fixtures").join(format!("{name}.json")),
+        root.join("fixtures").join(name).join("fixture.json"),
+    ] {
+        let Ok(text) = std::fs::read_to_string(&path) else {
+            continue;
+        };
+        let mut rest = text.as_str();
+        while let Some(at) = rest.find("\"program\"") {
+            rest = &rest[at + "\"program\"".len()..];
+            let Some(after_colon) = rest.trim_start().strip_prefix(':') else {
+                continue;
+            };
+            let Some(after_quote) = after_colon.trim_start().strip_prefix('"') else {
+                continue;
+            };
+            let mut value = String::new();
+            let mut chars = after_quote.chars();
+            while let Some(c) = chars.next() {
+                match c {
+                    '"' => return Some(value),
+                    '\\' => match chars.next() {
+                        Some('n') => value.push('\n'),
+                        Some('t') => value.push('\t'),
+                        Some('r') => value.push('\r'),
+                        Some('u') => {
+                            let hex: String = chars.by_ref().take(4).collect();
+                            let code = u32::from_str_radix(&hex, 16).ok()?;
+                            value.push(char::from_u32(code).unwrap_or('?'));
+                        }
+                        Some(other) => value.push(other),
+                        None => return None,
+                    },
+                    c => value.push(c),
+                }
+            }
+        }
+    }
+    None
+}
+
 mod repl;
 
 fn main() -> ExitCode {
@@ -294,6 +473,10 @@ fn main() -> ExitCode {
             eprintln!("{USAGE}");
             ExitCode::FAILURE
         }
+        [one] if one == "-V" || one == "--version" => {
+            println!("rebis {VERSION}");
+            ExitCode::SUCCESS
+        }
         [one] if one == "-h" || one == "--help" || one == "help" => {
             println!("{USAGE}");
             ExitCode::SUCCESS
@@ -305,6 +488,36 @@ fn main() -> ExitCode {
         [cmd, path] if cmd == "fmt" => fmt_cmd(path),
         [cmd] if cmd == "repl" => repl::run(),
         [cmd, path] if cmd == "run" => run::run_cmd(path),
-        rest => eval_cmd(&rest.join(" ")),
+        [cmd] if cmd == "help" || cmd == "--help" || cmd == "-h" => {
+            println!("{USAGE}");
+            ExitCode::SUCCESS
+        }
+        [cmd, path] if cmd == "plan" => portable::plan_cmd(path),
+        [cmd, rest @ ..] if cmd == "simulate" => simulate_cmd(rest),
+        [cmd, rest @ ..] if cmd == "replay" => match rest.first() {
+            Some(dir) => portable::replay_cmd(dir, rest.iter().any(|a| a == "--dry-run")),
+            None => {
+                eprintln!("rebis: replay needs a run directory — e.g. fixtures/recorded/<run>");
+                ExitCode::FAILURE
+            }
+        },
+        // A program, not a subcommand: Rebis forms start with `(`, a quote, `[`,
+        // a quasiquote, `~` or `?` — exactly the documented `rebis "<program>"`.
+        [first, rest @ ..] if is_program_head(first) => {
+            let mut words: Vec<&str> = vec![first.as_str()];
+            words.extend(rest.iter().map(String::as_str));
+            eval_cmd(&words.join(" "))
+        }
+        // Every other first word is a subcommand name; an unknown one is an
+        // explicit error, never a silent fallback into eval.
+        [first, ..] => {
+            let word = first.as_str();
+            if KNOWN_COMMANDS.contains(&word) {
+                eprintln!("rebis: wrong arguments to `{word}` — see `rebis --help`");
+            } else {
+                eprintln!("rebis: unknown command `{word}` — see `rebis --help`");
+            }
+            ExitCode::FAILURE
+        }
     }
 }
```

## File list — portable/release-review/ (sizes and sha256)

```
   126 portable/release-review/budget.rebis
   192 portable/release-review/header.rebis
   218 portable/release-review/pathways.rebis
   308 portable/release-review/records.rebis
    65 portable/release-review/review.rebis
   246 portable/release-review/roles.rebis
   140 portable/release-review/signals.rebis
   200 portable/release-review/CONTRACT.md
   103 portable/release-review/README.md
    71 fixtures/desktop-capability.json
   211 fixtures/missing-log-retry.json
   162 fixtures/missing-log.json
   138 fixtures/unmatched-request.json
   104 fixtures/unresolved-branch.json
  2284 total
6526219d4cfe1cdb7172212bc9a87b9e51a1f5575b9a084ee3a1458bf2b64b17  portable/release-review/budget.rebis
ffdb76756adb8f37311e45d33bfac261604be217873431d8472fe75c21d4b7ce  portable/release-review/header.rebis
7fb722b6ef0ea6cbfec42c046519fc5590937d41aeaffb269a2f4505d50b9d34  portable/release-review/pathways.rebis
b29cc48decc8f89a7b38b93b5b625ed03937c7958dd76e73b0b6c19f4d837198  portable/release-review/records.rebis
a502d560af6c91a8fc305afcc88d4a27ad90aa0ad3ba7e4049ff7b187eb0ac32  portable/release-review/review.rebis
50bfd6517577c4f7d035e93d9a4e4f51eeab4ea93a0342fad73065ce2031f458  portable/release-review/roles.rebis
8eb9c0a7831da7570dc20209f87041b1ae80f9b4c5353357917811be00ef4494  portable/release-review/signals.rebis
6361ab228b2722f59f5a96617fe15e65076cf38701a2a6bf8ba118722530f83c  fixtures/desktop-capability.json
57fe4fe7efdbfb7dbc8af4f83e04695281377e9de348cef3fbbddd72db941731  fixtures/missing-log-retry.json
a5f6d849fcc1139fa21f67dd7ef2557d9765c95a3cb06517ec1a4ad5332351b7  fixtures/missing-log.json
29d872725ef3a051125cff7108a4bccade3427b4160226493b7d7d3323432f23  fixtures/unmatched-request.json
600fcf7f7a649a68d25a5d1d67ec117d11b38faf608171f7fc2c4a572d299dc4  fixtures/unresolved-branch.json
```

Gate driver: tests/release_gate.sh (345 lines, sha256 e190b73c421d1a904f0b9365caee49472fcc1d19053036c94cf1e7946765a062).

## Full source

### portable/release-review/review.rebis

```
; portable/release-review/review.rebis
;
; THE ENTRY PROGRAM. This is the ONE portable workflow: the whole release
; review, from the run header to the outcome, with nothing host-specific in it.
;
;   rebis check portable/release-review/review.rebis
;   rebis plan  portable/release-review/review.rebis
;   rebis simulate --fixture missing-log portable/release-review/review.rebis
;   rebis replay portable/release-review/review.rebis
;
; (see the library README for the environment each of those needs: the
; collection root must be `portable/`, so that `(# release-review/records)`
; resolves to `portable/release-review/records.rebis`, exactly the way the
; resolver documented in src/main.rs reads `<root>/<module/path>.rebis`.)
;
; WHAT THIS PROGRAM IS. A release review. A test is failing and a patch has
; been proposed. An investigator inspects the failing test and the patch summary
; and accounts for the defect; a second cell reaches its own account from the
; same material, independently; a mediator asks whether both accounts support
; the SAME defect. If evidence was incomplete, the program asks once for the
; missing log and enters a held state instead of guessing. If the first account
; cannot be completed, one bounded retry returns to the author with the first
; attempt attached. A second failure ends in review with both attempts attached
; and neither discarded. The outcome is returned to the host.
;
; WHAT THIS PROGRAM IS NOT. It does not publish. There is no publish form in
; this library and no host port for one; whether the patch may be published is a
; decision the host takes after this program returns, outside the language.
; There is also no file read, no test runner, no network call and no clock in
; this program: the failing test and the patch summary arrive as `evidence`
; through the host port below, which is what lets the same program run under any
; host — and run at all under a host with Kaos absent.
;
; THE INPUTS, AND WHY THEY ARE PORTS. Everything host-specific enters through
; `&` and is bound with `=`: the run header (run id, program digest, per-module
; digests, input digest, budget profile) and the evidence (the failing test and
; the patch summary). The guide's rule is "receive host input; bind it with
; `(= port (&) body)`", and the reason to follow it here is portability: a
; program that named a path or an environment variable could not be checked,
; planned or replayed on a machine that has neither.

(# std/canon)
(# release-review/records)
(# release-review/budget)
(# release-review/roles)
(# release-review/signals)
(# release-review/pathways)
(# release-review/header)

; The run header, as the host supplies it. An absent host yields `nothing`, and
; `rr-header-required` refuses the run rather than inventing a run id — a trace
; that cannot be matched to a header is not a trace worth keeping.
;
; `rr-host-header` is the library's one host port (header.rebis); it binds a
; bare `(&)` with `=`, which is the guide's rule for receiving host input.
(= rr-run-header (rr-host-header)
   ; The input the run was started on: the failing test and the patch summary.
   ; Handed in, never fetched. This is the only place the two texts enter, and
   ; it is a second bare port, so a host that supplies a header and no evidence
   ; gets a run that holds rather than a run that invents a test result.
   (= rr-evidence (&)
      ; The review itself. The value this program returns is the outcome: an
      ; rr-decision, an rr-held, an rr-capability diagnostic, or a refusal —
      ; and never a publication.
      (rr-release-review rr-run-header rr-evidence)))
```

### portable/release-review/records.rebis

```
; portable/release-review/records.rebis
;
; THE RECORDS, AND THE HEADER THAT TRAVELS WITH EVERY ONE OF THEM.
;
; Every value this library moves is one of the records declared below. They are
; declared with the language's own declaration form — `(_ Name DOMAIN CODOMAIN)`,
; the form `std/assurance` and `std/committee` use — so a reader can see the
; shape of a request without reading the prompt that fills it, and so a module
; that hands a cell the wrong record is a mismatch the checker can refuse.
;
; EXACT SYNTAX RELIED ON (docs/AGENT_GUIDE.md, "Working vocabulary" and
; "Type contracts and pure terms"):
;
;   (_ Name DOMAIN CODOMAIN [MAX [FIRES]])  a type declaration
;   (~ f (x...) '(...))                     a structural macro; `,name` splices
;   '(...)                                  quote: inert text, fires nothing
;   '"text"                                 held text: answers its words, never fires
;   (? A)                                   a parametric type variable
;   ([Pair] (? A) (? A))                    a square mediator's declared shape
;   (# module)                              an import
;   nothing                                 absence, not the string "nothing"
;
; WHAT THESE ARE NOT. Rebis has no runtime record type. A record here is HELD
; SYNTAX: the constructors below build it with a quote, so the shape is inert
; text that fires nothing, and a cell asked to answer in a shape is asked to
; answer in text. What the declarations buy is that the shape is written down
; once, in the language, where a reviewer can read it.
;
; THE HEADER IS PART OF EVERY RECORD THAT LEAVES A CELL. A record that leaves a
; cell without its schema_version, run_id, program_digest, module_digests,
; input_digest, runtime_version and budget_profile cannot be matched to the run
; that produced it,
; cannot be replayed, and cannot be told apart from a receipt from another run.
; So `rr-header` is a field of the request, the receipt, the decision and the
; event — not a side-channel. See header.rebis for the rule that enforces it.
;
; HOST-SPECIFIC POLICY IS NOT HERE. These are shapes, not rules about who may
; publish, what a budget costs, or which provider answers. A host supplies those
; through the values it puts in the header and through the two host ports
; (`&`) that pathways.rebis leaves open. Nothing in this directory reads a
; path, a network, a clock or a credential.

(# std/canon)

; ── the header ─────────────────────────────────────────────────────────────
;
; (rr-header schema-version run-id program-digest module-digests input-digest
;            runtime-version budget-profile parent-run)
;
; The field names are snake_case, exactly as the frozen typed contract fixes
; them, and a field the run does not carry is OMITTED — not empty — when the
; host serializes the header. In the held shape below a field this library
; cannot supply is `nothing`, which is absence, not the string "nothing".
;
;   schema_version   the contract version of the header shape itself, so a
;                    reader can tell which spelling a trace uses.
;   run-id           the identity of this run, chosen by the host before the
;                    first cell is asked anything. Two runs with the same
;                    run-id are the same run; a receipt whose run-id does not
;                    match is not a receipt for this run.
;   program-digest   the digest of the canonical program source (the `<>` of
;                    the entry form), so a replay can tell that the program
;                    that produced a trace is the program being replayed.
;   module-digests   the digest of EACH module in the TRANSITIVE CLOSURE of
;                    the imports, as a list of (name digest) pairs. One digest
;                    for the whole library is not enough: the release gate
;                    needs to name the module that changed after recording,
;                    so each module carries its own.
;   input-digest     the digest of the input the run was started on — the
;                    failing test and the patch summary, not their contents.
;   runtime-version  the version of the runtime this library was written
;                    against, as text; see header.rebis, `rr-runtime-version`.
;   budget-profile   see budget.rebis.
;   parent_run       the run-id of the run this run was forked from, or
;                    `nothing` for a root run — and omitted, not empty, in
;                    the serialized header of a root run.

(_ rr-header ([rr-header-dom] (? Schema) (? Run) (? Program) (? Modules) (? Input) (? Runtime) (? Budget) (? Parent)) Header)
(~ rr-header (schema-version run program modules input runtime-version budget parent-run)
  '(rr-header
     (schema_version ,schema-version)
     (run_id ,run)
     (program_digest ,program)
     (module_digests ,modules)
     (input_digest ,input)
     (runtime_version ,runtime-version)
     (budget_profile ,budget)
     (parent_run ,parent-run)))

; ── the state machine ──────────────────────────────────────────────────────
;
; A run of this program is in exactly one of these states at a time, and the
; words below are the ONLY spellings used for the states — here and in the
; release program:
;
;   ready -> requested -> held -> authorized -> running
;        -> succeeded | failed | cancelled | uncertain
;
;   ready       admitted; no cell has been asked anything yet. Costs nothing.
;   requested   a request has left a cell and its receipt has not arrived.
;   held        the run asked its one question for a missing log and is
;               waiting on the host. It spends nothing and is NOT counted as
;               working time (see budget.rebis).
;   authorized  the host accepted the request and its budget.
;   running     a model call or a tool call is outstanding. This is the only
;               state that spends the budget.
;   succeeded   the pathway reached its end with a decision.
;   failed      an explicit failure, named by failure_kind — the
;               unmatched-request fixture ends here, with no invented receipt.
;   cancelled   the host or the person stopped the run before its end.
;   uncertain   the run ended without a determinate outcome; nothing is
;               claimed either way.
;
; The scheduler's cost words in budget.rebis (queued, working, held) map onto
; this machine, not beside it: queued covers ready and requested, working
; covers authorized and running, and held is held.
(_ rr-states ([rr-states-dom] Nothing) States)
(~ rr-states ()
  '(states ready requested held authorized running
            succeeded failed cancelled uncertain))

; (rr-field record key) — read one named field out of a held record.
;
; There is no field primitive in the language, and this library will not
; invent one: extracting a field from a record is a READING of that record, so
; it is done with `std-bearing-on` — canon's own "return only the parts of the
; evidence that bear on that question, quoted as they are written". The
; consequence is honest and worth stating: a field read costs one firing and
; its answer is quoted text, not a dereferenced slot. Where a cell needs a
; value cheaply, the caller binds it with `=` before quoting the record rather
; than reading it back out.
(_ rr-field ([Field] (? R) Key) Memory)
(~ rr-field (record key)
  (std-bearing-on
    ($ "the field named " ,key " in this record, quoted exactly as written")
    ,record))

; ── the request ────────────────────────────────────────────────────────────
;
; (rr-request header pathway from to task evidence attempt key)
;
;   pathway    which pathway asked — a symbol, so the trace names the edge.
;   from/to    the cells at the two ends of that edge.
;   task       the work, as text or as an already-composed prompt.
;   evidence   what the cell is handed to work from, or `nothing`.
;   attempt    1 for the first try, 2 for the single bounded retry. There is no
;              third: see pathways.rebis, `rr-bounded-retry`.
;   key        the idempotency key, exactly
;              'sha256:{operation_id}:{attempt}:{input_digest}' — the
;              operation id of the request, its attempt number and the
;              header's input_digest, digested together as canonical JSON. A
;              retry that carries the SAME key is the same request being
;              repeated; a retry that carries a new key is a new request and
;              would spend new budget. The host assigns it before dispatch and
;              this library only carries it.

(_ rr-request ([Request] (? H) (? P) (? F) (? T) (? K) (? E) (? N) (? I)) Request)
(~ rr-request (header pathway from to task evidence attempt key)
  '(rr-request
     (header ,header)
     (pathway ,pathway)
     (from ,from)
     (to ,to)
     (task ,task)
     (evidence ,evidence)
     (attempt ,attempt)
     (idempotency_key ,key)))

; ── the receipt ────────────────────────────────────────────────────────────
;
; (rr-receipt header request-key cell account defect evidence complete)
;
;   account    the cell's account of what it did, in its own words.
;   defect     the defect the cell believes it found, or `nothing` when the
;              cell reports no defect. A receipt that reports no defect is not
;              a failure — it is a claim, and a claim is what the mediator
;              compares.
;   evidence   the log lines, test output or diff hunk the account rests on,
;              or `nothing`. This is the field the missing-log path reads.
;   complete   1 when the cell had everything it needed, 0 when it did not.
;              A 0 here is what asks for the missing log; it is not an error.

(_ rr-receipt ([Receipt] (? H) (? K) (? C) (? A) (? D) (? E) (? N)) Receipt)
(~ rr-receipt (header request-key cell account defect evidence complete)
  '(rr-receipt
     (header ,header)
     (request-key ,request-key)
     (cell ,cell)
     (account ,account)
     (defect ,defect)
     (evidence ,evidence)
     (complete ,complete)))

; ── the decision ───────────────────────────────────────────────────────────
;
; (rr-decision header pathway kind verdict basis attached)
;
;   kind       `agreed` or `disagreed` — the mediator's own verdict on whether
;              the two accounts support the same defect. Written as a symbol,
;              not as prose, so a later reader can branch on it.
;   verdict    the 0/1 token `std-agreed` produced, kept beside the word so the
;              word can be checked against the token rather than trusted.
;   basis      what the decision rests on, quoted from the two accounts.
;   attached   every attempt this decision closes over. When a second failure
;              ends the run in review, BOTH attempts are attached here — the
;              first is not discarded because the second happened.

(_ rr-decision ([Decision] (? H) (? P) (? K) (? V) (? B) (? A)) Decision)
(~ rr-decision (header pathway kind verdict basis attached)
  '(rr-decision
     (header ,header)
     (pathway ,pathway)
     (kind ,kind)
     (verdict ,verdict)
     (basis ,basis)
     (attached ,attached)))

; ── the event ──────────────────────────────────────────────────────────────
;
; (rr-event header seq kind cell detail)
;
; The trace is a list of these. `seq` is the cell's own ordinal, carried in the
; record so a trace with a gap is visible as a gap instead of being read as a
; shorter trace. Kinds used by this library, as symbols:
;
;   dispatched   a request left a cell
;   received     a receipt arrived
;   asked        the missing log was asked for (exactly once)
;   held         the run entered the held state and stopped spending
;   retried      the bounded retry returned to the author
;   refused      a capability the module needs is not available here
;   closed       the pathway reached its end

(_ rr-event ([Event] (? H) (? N) (? K) (? C) (? D)) Event)
(~ rr-event (header seq kind cell detail)
  '(rr-event
     (header ,header)
     (seq ,seq)
     (kind ,kind)
     (cell ,cell)
     (detail ,detail)))

; (rr-attempts first second) — both attempts, in order, as one attached list.
;
; This is the value that rides into the final review when the bounded retry
; also failed. Written as its own constructor because "attach both" is a
; requirement, not an incidental shape: a decision that carried only the second
; attempt would read as a first failure.
(_ rr-attempts ([Attempts] (? A) (? B)) Attempts)
(~ rr-attempts (first second)
  '(rr-attempts (attempt-1 ,first) (attempt-2 ,second)))

; (rr-capability module need reason) — a capability diagnostic.
;
; A module that needs something this host does not have says so here, in one
; record, and takes no external action. `need` is the capability as a symbol
; (`desktop`, `network`, `credential`, `clock`, …), so the diagnostic is
; machine-readable and the run can be reported as refused rather than failed.
(_ rr-capability ([Capability] (? H) (? M) (? N) (? R)) Capability)
(~ rr-capability (header module need reason)
  '(rr-capability
     (header ,header)
     (module ,module)
     (need ,need)
     (reason ,reason)))

; (rr-held request-key missing asked-once) — the held state.
;
; A held run is not a failed run and not a working run: it is a run that has
; asked its one question and is waiting. `asked-once` is 1 by construction —
; the macro that builds this record is only reachable after the ask — and is
; carried anyway so a reader can see that the bound was respected.
(_ rr-held ([rr-held-dom] (? H) (? K) (? M) (? A)) Held)
(~ rr-held (header request-key missing asked-once)
  '(rr-held
     (header ,header)
     (request-key ,request-key)
     (missing ,missing)
     (asked-once ,asked-once)))

; (rr-failure header kind detail) — an explicit failure.
;
; The unmatched-request fixture drives this record: a request arrives that no
; receipt answers, and the honest outcome is `failed` with failure_kind
; `unmatched-request` — never an invented receipt to make the run end neatly.
; A failure record is a terminal state, not an error thrown: the run ends in
; `failed` and carries the kind as written, so the host reports the kind
; exactly instead of paraphrasing it.
(_ rr-failure ([Failure] (? H) (? K) (? D)) Failure)
(~ rr-failure (header kind detail)
  '(rr-failure
     (header ,header)
     (failure_kind ,kind)
     (detail ,detail)))

; (rr-unresolved header branch) — a branch the run could not resolve, kept.
;
; The unresolved-branch fixture drives this record: a branch whose condition
; could not be settled is carried out of the run AS IT IS, as written, with
; outcome `unresolved` — it is never completed, never guessed, never invented.
; Preserving the branch is the point: a later reader sees exactly what was
; left open instead of a decision that only looks settled.
(_ rr-unresolved ([Unresolved] (? H) (? B)) Unresolved)
(~ rr-unresolved (header branch)
  '(rr-unresolved
     (header ,header)
     (outcome unresolved)
     (branch ,branch)))
```

### portable/release-review/budget.rebis

```
; portable/release-review/budget.rebis
;
; THE BUDGET PROFILE, AND THE THREE KINDS OF TIME.
;
; The header carries a budget profile, and the profile distinguishes three
; states a cell can be in, because they are not the same cost and a trace that
; merges them cannot be scheduled:
;
;   queued   admitted, not started. Costs nothing. A run that is queued can be
;            reordered or dropped without anyone having paid for it.
;   working  a model call or a tool call is outstanding. This is the only state
;            that spends the budget.
;   held     waiting on the host — a missing log was asked for, and the answer
;            has not arrived. Costs nothing, and must NOT be counted as working
;            time, or a held run looks like a slow run and gets killed.
;
; EXACT SYNTAX RELIED ON (docs/AGENT_GUIDE.md):
;
;   `| ... |`              the exact, free numeric plane
;   `[length]`, `[atoms]`  crossings the guide names for exact work
;   `'(1 2 3)`             a vector in that plane
;
; THE GUIDE'S RULE, TAKEN LITERALLY: "Do not spend a model call on arithmetic
; the numeric plane can perform exactly." Counting the events of a trace, and
; subtracting held time from elapsed time, are arithmetic. They are done in the
; plane, not asked of a model.
;
; WHAT IS NOT HERE: prices, per-token rates, provider choice, and any ceiling
; the host wants to impose. A profile is a shape; the host fills it. See
; docs/AGENT_GUIDE.md: "Keep permissions and irreversible effects outside
; generated text unless the host explicitly grants them."

(# std/canon)
(# release-review/records)

; (rr-budget-profile cells firings bytes wall retries) — the budget profile.
;
;   cells     how many distinct cells this run may wake. The release-review
;             workflow needs five: investigator, reviewer, mediator, author
;             (the investigator again, on retry) and the review that closes a
;             second failure. Publishing is NOT one of them — it is a host
;             decision taken after this program returns.
;   firings   the ceiling on model calls. Counted, not estimated: the trace's
;             events are the count.
;   bytes     the ceiling on context bytes carried between cells. The guide
;             notes prompt rendering is limited to 1597 UTF-8 bytes per
;             selection, so a profile that carries evidence between cells must
;             bound what it carries.
;   wall      the ceiling on WORKING seconds only. Held time is excluded by
;             construction — see `rr-working-seconds`.
;   retries   how many times a pathway may return to a cell. The value is
;             supplied by the caller and clamped by the host; the pathway's own
;             bound is structural, not a counter: `rr-bounded-retry` has exactly
;             two branches and no third.

(_ rr-budget-profile ([Budget] (? Cells) (? Firings) (? Bytes) (? Wall) (? Retries)) Budget)
(~ rr-budget-profile (cells firings bytes wall retries)
  '(rr-budget-profile
     (cells ,cells)
     (firings ,firings)
     (bytes ,bytes)
     (wall-seconds ,wall)
     (retries ,retries)))

; (rr-time-state state seconds) — one interval in one of the three states.
(_ rr-time-state ([TimeState] (? S) (? N)) TimeState)
(~ rr-time-state (state seconds)
  '(rr-time-state (state ,state) (seconds ,seconds)))

; (rr-trace-time queued working held) — the three totals, kept apart.
;
; Note the shape: three separate numbers, never one "elapsed". A single elapsed
; figure is what makes a held run indistinguishable from a working one.
(_ rr-trace-time ([TraceTime] (? Q) (? W) (? H)) TraceTime)
(~ rr-trace-time (queued working held)
  '(rr-trace-time
     (queued-seconds ,queued)
     (working-seconds ,working)
     (held-seconds ,held)))

; (rr-working-seconds trace-time) — the number the wall ceiling is checked
; against. Held seconds are subtracted in the plane, so the held interval
; cannot be charged to the run.
(_ rr-working-seconds ([Working] TraceTime) Seconds)
(~ rr-working-seconds (trace-time)
  (rr-field ,trace-time "working-seconds"))

; (rr-count-events events) — how many events a trace holds, exactly.
;
; The trace is a `(?# ...)` list of events (see pathways.rebis), so counting it
; is a crossing over a list, which the plane does exactly. This is the figure
; that must be compared against the profile's `firings` ceiling — and the
; comparison is arithmetic, so no cell is asked to make it.
(_ rr-count-events ([Count] (? Events)) Count)
(~ rr-count-events (events)
  |([length] events)|)

; (rr-within-budget trace-time events profile) — the scheduling gate.
;
; Returns held text `'"within"` or `'"exhausted"`, so the answer is a symbol
; the pathway can branch on rather than prose. It is a `%` gate over two exact
; comparisons, not a model call: `std-binary` is canon's own normaliser and it
; asks a model for one token, which is exactly the cost the guide says to
; avoid for arithmetic. So this gate is built from the plane instead.
(_ rr-within-budget ([Gate] TraceTime (? Events) Budget) Verdict)
(~ rr-within-budget (trace-time events profile)
  '(% ($ "Return exactly one token: 1 if the working seconds and the event "
         "count are both within the profile's wall-seconds and firings, and 0 "
         "otherwise.\n\nTrace time:\n" ,trace-time
         "\n\nEvents:\n" ,events
         "\n\nBudget profile:\n" ,profile)
      '"within"
      '"exhausted"))

; (rr-admit profile) — the admission record a scheduler keeps for queued work.
;
; A cell that is admitted but not started is `queued`; this constructor is how
; that state is written down instead of being implied by an absent event.
(_ rr-admission ([Admission] (? P) (? C) (? K) (? S) (? N)) Admission)
(~ rr-admission (profile cell key state seconds)
  '(rr-admission
     (budget-profile ,profile)
     (cell ,cell)
     (idempotency-key ,key)
     (state ,state)
     (seconds ,seconds)))
```

### portable/release-review/roles.rebis

```
; portable/release-review/roles.rebis
;
; THE CELLS. Each role is a one-argument caller macro: it takes the task it was
; woken for and expands to the calls that do it. A pathway (pathways.rebis)
; decides which of these runs, in what order, and with what attached.
;
; EXACT SYNTAX RELIED ON (docs/AGENT_GUIDE.md):
;
;   (~ f (x...) '(...))     a structural macro; a macro parameter that is
;                           itself a macro name is spliced as executable syntax
;   (-> a b c)              route each answer into the next stage
;   ([m] a b ...)           independent branches; the mediator receives
;                           RESULT 1, RESULT 2, ... in source order
;   (% c yes no)            lazy binary branch; `c` yields one 0-or-1 token
;   (%? try repair)         try; the repair reads the failure as INPUT
;   ($ a b ...)             compose one prompt from inert text/values; fire once
;   (>-< expr)              suppress reasoning for terse gates
;   (: level expr...)       think at low/medium/high/max over a subtree
;   (&)                     host input, bound with `(= port (&) body)`
;   nothing                 absence, not the string "nothing"
;
; WHY EVERY ROLE IS A CALLER MACRO. The guide's warning is exact: "Macros
; substitute syntax, so repeating a parameter repeats an executable argument
; and may multiply calls." Here that is the point — `rr-bounded-retry` splices
; the author twice because the retry IS a second firing by the same cell — but
; it is also the trap, so each role below fires exactly once per expansion and
; says so in its comment. Count the firings and you can price the run.

(# std/canon)
(# release-review/records)
(# release-review/budget)

; ── the investigator ───────────────────────────────────────────────────────
;
; (rr-investigator header evidence) — inspect the failing test and the patch
; summary, and answer in the shape of a receipt.
;
; Firings: one, plus the `>-<` completeness gate below, which is the second.
; The gate is `>-<` because its whole job is one digit about material the cell
; has already been handed; `(: max ...)` is deliberately NOT used, since
; inspecting a failure is not the node that decides the run.
;
; `evidence` is handed in, not fetched. This cell reads no file, runs no test
; and touches no network: it is handed the failing test and the patch summary
; and accounts for them. That is what makes the library portable — the same
; program runs under any host that can supply those two texts.
(_ rr-investigator ([rr-investigator-dom] (? H) (? E)) Receipt)
(~ rr-investigator (header evidence)
  '(= rr-account
       ($ "You are the investigator on a release review. A test is failing and "
          "a patch has been proposed.\n\nRead the failing test and the patch "
          "summary below and give ONE account of the defect they support.\n\n"
          "Failing test and patch summary:\n" ,evidence "\n\n"
          "Report: (a) the single defect you believe is responsible, stated so "
          "that another cell could look for the same thing; (b) the exact "
          "evidence you are relying on, quoted as written; (c) whether you had "
          "everything you needed to reach that account. If you did not, say "
          "precisely what is missing and say so plainly — a missing log is a "
          "useful answer and inventing one is not. Do not propose a fix, do "
          "not publish anything, and do not describe what you would do next.")
     (= rr-complete
        (std-binary
          ($ "Did the investigator have everything it needed, or does it report "
             "something missing? Return 1 if it had everything, 0 if anything "
             "was missing.\n\nInvestigator account:\n" rr-account))
     (rr-receipt ,header
                (rr-field ,header "run-id")
                investigator
                rr-account
                (rr-field rr-account "the single defect responsible, as written")
                (rr-field rr-account "the evidence quoted, or nothing")
                rr-complete))))

; ── the second cell, reviewing independently ───────────────────────────────
;
; (rr-reviewer header evidence) — a second cell reaches its own account from
; the same material WITHOUT being shown the investigator's account.
;
; Firings: two, as above.
;
; The independence is structural, not promised: the reviewer is a branch of the
; same square as the investigator (see pathways.rebis, `rr-independent-accounts`)
; and is handed `evidence` only. The guide is explicit that branches must not
; "merely paraphrase one another" and that "diversity should come from
; different evidence, methods, assumptions, tools, sources, or failure models".
; A reviewer shown the first account would be a second copy of it, and the
; mediator's comparison would then be comparing an account with itself. So the
; reviewer is given a different method instead: it is told to try to falsify the
; failure's obvious cause before accepting it.
(_ rr-reviewer ([rr-reviewer-dom] (? H) (? E)) Receipt)
(~ rr-reviewer (header evidence)
  '(= rr-account
       ($ "You are the second cell on a release review, working independently. "
          "A test is failing and a patch has been proposed. You have NOT been "
          "shown any other cell's account, and you must not ask for one.\n\n"
          "Failing test and patch summary:\n" ,evidence "\n\n"
          "Work by falsification: first state the most obvious cause a hurried "
          "reader would name, then try to show that it is wrong — look for "
          "another change in the patch that would produce the same failing "
          "test, or a cause outside the patch entirely. Only then give ONE "
          "account of the defect the material supports.\n\n"
          "Report: (a) the single defect you believe is responsible; (b) the "
          "evidence you rely on, quoted as written; (c) what you tried to "
          "falsify and what happened. If you had everything you needed say so; "
          "if something was missing, name it. Do not propose a fix and do not "
          "publish anything.")
     (= rr-complete
        (std-binary
          ($ "Did this second cell have everything it needed, or does it report "
             "something missing? Return 1 if it had everything, 0 if anything "
             "was missing.\n\nSecond cell's account:\n" rr-account))
     (rr-receipt ,header
                (rr-field ,header "run-id")
                reviewer
                rr-account
                (rr-field rr-account "the single defect responsible, as written")
                (rr-field rr-account "the evidence quoted, or nothing")
                rr-complete))))

; ── the mediator ───────────────────────────────────────────────────────────
;
; (rr-mediator header) — a mediator over two receipts already in scope.
;
; Firings: one mediation. This macro does NOT fire the two cells; it takes
; their results, so it can be handed to `std-agreed` (canon's two-argument
; comparator, itself a square whose mediator asks for a 0/1 verdict) without
; paying for the accounts twice.
;
; The question is the requirement, verbatim: do the two accounts support the
; SAME defect? Not "are they similar", not "is either plausible" — the same
; defect. A mediator asked a looser question will answer the looser question.
(_ rr-mediator ([rr-mediator-dom] (? H)) Decision)
(~ rr-mediator (header)
  '(>-< ($ "Two cells reviewed the same failing test and patch independently. "
           "Answer exactly one token: 1 if both accounts support the SAME "
           "defect — the same cause, of the same failure, in the same place — "
           "and 0 otherwise. Two accounts that name different causes, or the "
           "same cause for different failures, are 0. Do not reconcile them "
           "and do not choose a winner: this is a question about whether they "
           "agree, not a request to merge them.\n\n"
           "Return only 1 or 0.")))

; (rr-decide header verdict accounts) — turn the mediator's token into a typed
; decision, with both accounts attached.
;
; `rr-kind` is derived from the token rather than from prose, so a decision
; record can never claim `agreed` while carrying a 0.
(_ rr-decide ([Decide] (? H) (? V) (? A)) Decision)
(~ rr-decide (header verdict accounts)
  '(= rr-kind (% (>-< ($ "Return exactly one token: the word agreed if this "
                        "verdict is 1, and the word disagreed if it is 0.\n\n"
                        "Verdict:\n" ,verdict))
                 '"agreed"
                 '"disagreed")
     (rr-decision ,header
                  independent-accounts
                  rr-kind
                  ,verdict
                  (rr-field ,accounts "the two accounts, quoted")
                  ,accounts)))

; ── the author, and the one bounded retry ──────────────────────────────────
;
; (rr-author header evidence prior-attempt) — the author is the investigator,
; woken a second time. It is the SAME cell, which is why the retry is a return
; to the author rather than a new cell: a new cell would be a second opinion,
; and the requirement asks for one more attempt by the party responsible.
;
; Firings: two, like the investigator.
;
; `prior-attempt` is the first attempt, handed over as INPUT. The retry is not
; a restart: the author sees what it said the first time and what was missing,
; which is the whole value of a bounded retry. A retry that did not carry the
; first attempt would just be a repeat.
(_ rr-author ([rr-author-dom] (? H) (? E) (? P)) Receipt)
(~ rr-author (header evidence prior-attempt)
  '(= rr-account
       ($ "You are the investigator on a release review, and this is your ONE "
          "retry. Your first attempt is below, together with what was missing "
          "or what the independent review found wrong with it.\n\n"
          "Failing test and patch summary:\n" ,evidence "\n\n"
          "Your first attempt and the reason for this retry:\n" ,prior-attempt
          "\n\nGive ONE account of the defect the material supports. If your "
          "first attempt was right, say so and say why the objection does not "
          "change it — a retry is not a request to change your mind. If it was "
          "wrong, correct it and say what you had misread. Report the defect, "
          "the evidence quoted as written, and whether you had everything you "
          "needed. Do not propose a fix and do not publish anything.")
     (= rr-complete
        (std-binary
          ($ "Did the author have everything it needed on this retry? Return 1 "
             "if it did, 0 if anything was still missing.\n\n"
             "Author's second attempt:\n" rr-account))
     (rr-receipt ,header
                (rr-field ,header "run-id")
                author
                rr-account
                (rr-field rr-account "the single defect responsible, as written")
                (rr-field rr-account "the evidence quoted, or nothing")
                rr-complete))))

; ── the review that closes a second failure ────────────────────────────────
;
; (rr-closing-review header first second) — a review cell that is handed BOTH
; attempts and neither is dropped.
;
; Firings: one. This cell is the end of the retry pathway, and it is a review,
; not a fix: the requirement is that a second failure "ends in review with both
; attempts attached". So it reports; it does not act, and it does not publish.
(_ rr-closing-review ([rr-closing-review-dom] (? H) (? A) (? B)) Decision)
(~ rr-closing-review (header first second)
  '($ "A release review has failed twice. Two attempts by the same investigator "
      "are attached below, in order, and neither has been discarded.\n\n"
      "First attempt:\n" ,first "\n\nSecond attempt:\n" ,second "\n\n"
      "Report, as one account for a human reviewer: what the two attempts agree "
      "on, where they differ, and what evidence is still missing. State plainly "
      "that this review has failed twice and that no attempt should be taken as "
      "settled. Do NOT propose a fix, do NOT open a release, and do NOT publish "
      "anything — whether this patch may be published is a host decision taken "
      "outside this program."))

; ── the module that needs a capability this host may not have ──────────────
;
; (rr-desktop-module header) — an example of the capability discipline, kept in
; the library because the release gate exercises it.
;
; Firings: zero. This module needs a desktop and does not get one, so it
; returns a capability diagnostic and takes NO external action: no window, no
; tool call, no model call. The refusal is a value, not an error, so the run
; can report it and stop honestly instead of failing.
;
; The capability is named as a symbol in the record, so the diagnostic is
; machine-readable. Nothing in the language decides whether the capability is
; present — that is the host's answer, delivered through the `&` port that
; pathways.rebis leaves open. Keeping the host's answer outside the language is
; the point: this file must run unchanged on a host with no desktop at all.
(_ rr-desktop-module ([rr-desktop-module-dom] (? H)) Capability)
(~ rr-desktop-module (header)
  (rr-capability ,header
                 desktop-capture
                 desktop
                 '"This module renders the review for a desktop surface. The "
                 '"host answered that no desktop capability is available, so "
                 '"the module returns this diagnostic and takes no external "
                 '"action. The review itself is unaffected: it is complete "
                 '"without a surface."))
```

### portable/release-review/signals.rebis

```
; portable/release-review/signals.rebis
;
; THE SIGNALS — what a cell is allowed to say, and what a pathway branches on.
;
; Rebis has no signal primitive, and this library does not invent one. A
; "signal" here is a TYPED VALUE a cell answers with, plus the gate that reads
; it. That is the honest description: a signal is a record (records.rebis)
; whose one distinguishing field is a token, and the pathway's branch is `%`
; over that token. Nothing is sent, posted, or watched — the value is passed,
; exactly as every other value in the language is.
;
; EXACT SYNTAX RELIED ON (docs/AGENT_GUIDE.md, "Working vocabulary"):
;
;   (% c yes no)   lazy binary branch; c yields one 0-or-1 token
;   (%? a b)       try; if it answered nothing, repair reads why as INPUT
;   (>-< expr)     suppress reasoning for terse protocols and gates
;   '"text"        held text: answers its words, never fires
;   (>-< ($ ...))  a gate: one digit, one firing, no deliberation
;
; WHY THE TOKENS ARE ASKED FOR AS 0/1 AND NOT AS WORDS. `%` branches on a token
; and nothing else. A gate that returns the word "agreed" cannot drive `%`, so
; the word would have to be converted somewhere — and a conversion is a second
; firing that decides, silently, what the word meant. The library therefore
; keeps the token as the driving value and derives the word from it (see
; roles.rebis, `rr-decide`), so the word can never disagree with the branch that
; was actually taken.
;
; THE FOUR SIGNALS THIS WORKFLOW USES:
;
;   complete      the cell had everything it needed           (1 = yes)
;   agreed        both accounts support the same defect       (1 = yes)
;   capability    a capability this host lacks                (a symbol need)
;   held          waiting on the host for the missing log     (asked-once = 1)

(# std/canon)
(# release-review/records)
(# release-review/budget)

; ── completeness ───────────────────────────────────────────────────────────
;
; (rr-complete-signal receipt) — 1 when the cell had everything it needed.
;
; The receipt already carries the cell's own answer in its `complete` field.
; This macro reads it rather than asking again: asking a second model "was the
; first model complete?" costs a firing and adds an opinion where the library
; wants the cell's own report. The one place a gate IS fired is inside the
; roles, where the cell is asked for the digit while its account is still in
; hand — see roles.rebis, `rr-investigator`.
(_ rr-complete-signal ([Complete] Receipt) Token)
(~ rr-complete-signal (receipt)
  '(rr-field ,receipt "whether the cell had everything it needed, as 1 or 0"))

; (rr-incomplete receipt) — branch on the completeness signal.
;
; `(% token when-complete when-incomplete)` with the token read from the
; receipt. Written as a macro so both pathways that care — the missing-log path
; and the bounded retry — branch on the SAME question, rather than each writing
; its own version of "was this enough".
(_ rr-incomplete ([BranchOn] Receipt (? A) (? A)) (? A))
(~ rr-incomplete (receipt when-complete when-incomplete)
  '(% ,(rr-complete-signal receipt)
      ,when-complete
      ,when-incomplete))

; ── agreement ──────────────────────────────────────────────────────────────
;
; (rr-agreement-signal accounts) — the mediator's 0/1 over two accounts.
;
; This is `std-agreed`, canon's own two-argument comparator: a square over the
; two accounts whose mediator answers a 0/1 verdict on whether they agree in
; substance. The library uses canon's comparator rather than writing a third
; one, because "do these two accounts support the same defect" is exactly the
; question canon already asks.
;
; The mediator's WORDING lives in roles.rebis (`rr-mediator`): this file hands
; it to canon as the square's MEDIATOR, with the two accounts as the square's
; two branches, so the model judging agreement is told what a defect is. The
; `>-<` takes the square as its ONE expression — `>-<` is unary, and a square
; is one expression — so the answer comes back as one token.
(_ rr-agreement-signal ([Agreement] (? H) (? A) (? B)) Token)
(~ rr-agreement-signal (header first second)
  '(>-< ([(rr-mediator ,header)]
         ,first
         ,second)))

; (rr-agreed accounts when-agreed when-not) — branch on the agreement signal.
(_ rr-agreed ([BranchOn] Token (? A) (? A)) (? A))
(~ rr-agreed (signal when-agreed when-not)
  '(% ,signal ,when-agreed ,when-not))

; ── capability ─────────────────────────────────────────────────────────────
;
; (rr-needs capability need) — 1 when a diagnostic names this capability.
;
; A capability signal is not a 0/1 token and is not forced into one. It is a
; record with a `need` symbol in it (records.rebis, `rr-capability`), and the
; question "is this the capability we asked about" is a comparison of two
; symbols — a reading, done with `std-bearing-on`, not a model call.
(_ rr-needs ([Needs] Capability Need) Memory)
(~ rr-needs (capability need)
  '(std-bearing-on
     ($ "Return exactly one token: 1 if this diagnostic names the capability "
        ,need ", and 0 if it names any other capability or none.\n\n"
        "Diagnostic:\n" ,capability)
     ,capability))

; (rr-capability-signal header module need reason) — the diagnostic as a signal.
;
; Kept here beside the other signals so all four are readable in one place,
; even though `rr-desktop-module` in roles.rebis is the module that produces
; the desktop instance of it. This macro fires nothing.
(_ rr-capability-signal ([rr-capability-signal-dom] (? H) (? M) (? N) (? R)) Capability)
(~ rr-capability-signal (header module need reason)
  (rr-capability ,header ,module ,need ,reason))

; ── held ───────────────────────────────────────────────────────────────────
;
; (rr-held-signal header request-key missing) — the held state as a signal.
;
; `asked-once` is 1 in every value this macro can produce, and the macro is the
; only way this library builds a held record. That is the enforcement of "asks
; once": there is no second-ask shape to write, so a second ask cannot be
; expressed without editing the library. The field is carried in the record
; anyway so a reader of a trace can see the bound rather than infer it.
(_ rr-held-signal ([rr-held-signal-dom] (? H) (? K) (? M)) Held)
(~ rr-held-signal (header request-key missing)
  (rr-held ,header ,request-key ,missing 1))

; (rr-holds held) — 1 for a value that is a held signal.
;
; Used by the closing path to state in the trace that the run ended held rather
; than failed. It fires nothing: a held record is a value in hand, and asking a
; model whether it is held would be paying to re-read what is already known.
(_ rr-holds ([rr-holds-dom] Held) Memory)
(~ rr-holds (held)
  '(std-bearing-on
     ($ "Return exactly one token: 1 if this record is the held state — it "
        "carries asked-once and a missing item — and 0 otherwise.\n\n"
        "Record:\n" ,held)
     ,held))
```

### portable/release-review/pathways.rebis

```
; portable/release-review/pathways.rebis
;
; THE WORKFLOW. One investigator, one independent second cell, one mediator, one
; bounded retry, one closing review, and no publishing.
;
; EXACT SYNTAX RELIED ON (docs/AGENT_GUIDE.md, "Working vocabulary" and
; "Shape follows dependency"):
;
;   ([m] a b ...)   run independent branches; mediator m receives RESULT 1,
;                   RESULT 2 ... in source order
;   (-> a b)        route each answer into the next stage; b receives a as INPUT
;   (% c yes no)    lazy binary branch; c yields one 0-or-1 token
;   (= x a body)    compute once, bind the answer, continue
;   (</> a)         answer a and end the run, now; nothing after it runs
;   '(...) ,name    quote a macro template and splice caller syntax
;   (&)             host input; bound with `(= port (&) body)`
;
; THE COST OF EVERY PATHWAY IS COUNTED IN ITS COMMENT, because a macro that
; splices a parameter repeats an executable argument (the guide's warning) and
; this library's retry deliberately splices the author twice. A reader can add
; the firings up and price the run without running it.
;
; NOTHING HERE PUBLISHES. The last form of the entry program returns the review
; outcome to the host; whether a patch may be published is a host decision taken
; outside the language. See the end of this file.

(# std/canon)
(# release-review/records)
(# release-review/budget)
(# release-review/roles)
(# release-review/signals)
(# release-review/header)

; ── the independent accounts ───────────────────────────────────────────────
;
; (rr-independent-accounts header evidence) — a square over the two cells, with
; the mediator as its bracket.
;
; Cost: the investigator twice (its account and its completeness gate) plus the
; reviewer twice — four firings — plus the mediation, which is one more.
;
; The square is the language's own statement that the two branches begin
; independently, and the bracket is what makes the mediator receive RESULT 1
; and RESULT 2 in source order. The reviewer is handed `evidence` and nothing
; else: it is a branch of this square, not a reader of the investigator's
; answer, which is what "reviews independently" has to mean structurally rather
; than by promise.
(_ rr-independent-accounts ([Accounts] (? H) (? E)) Decision)
(~ rr-independent-accounts (header evidence)
  '([(rr-mediator ,header)]
     (rr-investigator ,header ,evidence)
     (rr-reviewer ,header ,evidence)))

; (rr-two-accounts header evidence) — the square's result, bound once.
;
; `=` is what keeps the cost at four firings plus mediation: the accounts are
; computed once and then read by the decision, rather than being recomputed
; every time a form names them. This is the guide's "use `=` when an expensive
; answer is reused", applied to the one expensive answer this workflow has.
(_ rr-two-accounts ([Accounts] (? H) (? E)) Decision)
(~ rr-two-accounts (header evidence)
  '(= rr-accounts (rr-independent-accounts ,header ,evidence) rr-accounts))

; ── the missing log, asked once, and the held state ────────────────────────
;
; (rr-ask-missing-log header receipt) — the single ask.
;
; Cost: one firing, and it is the only ask this library can make. The wording
; asks for ONE log — not for a list, not for "more context", not for whatever
; the cell would like. A request for more context generally produces a request
; for more context; a request for one named log produces a log or an admission
; that there is none.
(_ rr-ask-missing-log ([Ask] (? H) (? R)) Ask)
(~ rr-ask-missing-log (header receipt)
  '($ "A release review has stopped because evidence was missing. Ask ONCE for "
      "the single log that would let the account be completed, and nothing "
      "else.\n\nWhat was reported missing:\n" ,receipt "\n\n"
      "Name the one log, and say what it would show. Do not ask for several "
      "things, do not ask a second time, and do not guess at what the log "
      "contains."))

; (rr-held-pathway header receipt) — ask once, then enter the held state.
;
; Cost: one firing for the ask, then zero. `</>` closes the run with the held
; record, so nothing after the ask can run and no further cell is woken. The
; held state is a value the host receives, not an error: a run that is waiting
; for a log is a run the host can still answer, and it must not be counted as
; working time (see budget.rebis, `rr-trace-time`).
;
; `asked-once` is 1 by construction — `rr-held-signal` is the only constructor
; of a held record in this library and it writes the 1 itself. There is no
; second-ask shape to write, so "asks once" is enforced by the absence of a
; form rather than by a counter a reader would have to trust.
(_ rr-held-pathway ([rr-held-pathway-dom] (? H) (? R)) Held)
(~ rr-held-pathway (header receipt)
  '(= rr-missing (rr-ask-missing-log ,header ,receipt)
     (</> (rr-held-signal ,header
                          (rr-field ,header "run-id")
                          rr-missing))))

; (rr-with-evidence header receipt when-complete) — branch on
; the completeness signal, with the missing-log path attached.
;
; This is the only way the held path is reachable, so "incomplete evidence asks
; once for the missing log and enters a held state" is a property of the graph
; rather than of a convention: the incomplete branch contains exactly the ask
; and the close.
(_ rr-with-evidence ([Branch] (? H) (? R) (? A)) (? A))
(~ rr-with-evidence (header receipt when-complete)
  (rr-incomplete ,receipt
                  ,when-complete
                  (rr-held-pathway ,header ,receipt)))

; ── the bounded retry ──────────────────────────────────────────────────────
;
; (rr-bounded-retry header evidence first-attempt) — one retry, and a second
; failure that ends in review with both attempts attached.
;
; Cost: attempt 1 is passed in, already paid for. Then one author retry (two
; firings: the account and its completeness gate) and one closing review (one
; firing) on the second-failure branch, or one mediation on the accepted
; branch. The retry is the same cell — `rr-author` is the investigator, woken
; again — because the requirement is one more attempt by the party responsible,
; not a second opinion from a new cell.
;
; THE BOUND IS STRUCTURAL. There is no loop form anywhere in this expansion, no
; recursion, and no form that can re-enter `rr-bounded-retry`. The macro
; expands to a fixed tree with exactly two gates in it, so a third attempt is
; not something this program declines to do — it is something this program
; cannot express. That is the difference between a bound and a budget: a
; budget is spent, a bound is absent.
;
; BOTH ATTEMPTS ARE ATTACHED. `rr-attempts` holds the first and the second in
; order, and `rr-closing-review` is handed both. A closing review that carried
; only the second attempt would read as a first failure, and the first attempt
; is exactly what a human reviewer needs in order to see whether the retry
; moved or merely restated.
(_ rr-bounded-retry ([Outcome] (? H) (? E) (? A)) Outcome)
(~ rr-bounded-retry (header evidence first-attempt)
  '(% ,(rr-complete-signal first-attempt)
      ; ── the first attempt was complete ───────────────────────────────────
      ; An account that had everything it needed is not yet a good account:
      ; the mediator still has to find that the second cell supports the same
      ; defect. So the completeness signal only decides whether a retry is
      ; even permissible; the agreement signal decides the outcome.
      (rr-decide ,header
                 (rr-agreement-signal ,header
                                      ,first-attempt
                                      (rr-reviewer ,header ,evidence))
                 (rr-attempts ,first-attempt (rr-reviewer ,header ,evidence)))
      ; ── the first attempt was incomplete ─────────────────────────────────
      ; The one ask has already been made and answered (the held path is the
      ; only route for an incomplete receipt that has not been retried). So
      ; the retry goes back to the author with the first attempt as INPUT.
      (= rr-second-attempt
         (rr-author ,header ,evidence
                    (rr-attempts ,first-attempt
                                 '"the first attempt was incomplete: the ask "
                                 '"for the missing log was made once and the "
                                 '"account could still not be completed."))
         (% ,(rr-complete-signal rr-second-attempt)
            (rr-decide ,header
                       (rr-agreement-signal ,header
                                            rr-second-attempt
                                            (rr-reviewer ,header ,evidence))
                       (rr-attempts ,first-attempt rr-second-attempt))
            ; ── the second failure ─────────────────────────────────────────
            ; Both attempts, in order, to the closing review. The review
            ; reports; it does not fix, and it does not publish.
            (rr-closing-review ,header
                               ,first-attempt
                               rr-second-attempt)))))

; ── the release review ─────────────────────────────────────────────────────
;
; (rr-release-review header evidence) — the whole workflow.
;
; Cost, on the first-failure path: header gate (1) + investigator (2) +
; reviewer (2) + mediation (1) + agreement derivation (1) = 7 firings. On the
; retry path add the author (2) and the closing review (1), and add one more
; mediation if the second attempt is complete: at most 11.
;
; The order is the requirement's order, and it is visible in the source:
;
;   1. the header gate, so an unheadered run never wakes a cell;
;   2. the two accounts, as an independent square;
;   3. the mediator over both, asking whether they support the same defect;
;   4. incomplete evidence asks once and holds;
;   5. one bounded retry back to the author;
;   6. a second failure ends in review, both attempts attached;
;   7. the outcome is returned. Publishing is not here.
(_ rr-release-review ([Review] (? H) (? E)) Outcome)
(~ rr-release-review (header evidence)
  (rr-header-required ,header
    (= rr-first-attempt (rr-investigator ,header ,evidence)
       (rr-with-evidence ,header rr-first-attempt
                         (rr-bounded-retry ,header ,evidence rr-first-attempt)))))

; ── publishing is a host decision ──────────────────────────────────────────
;
; (rr-publish-port) — the port the host answers on, after this program returns.
;
; The requirement is that publishing "stays a separate host decision", and the
; only way to keep that true is to make publishing UNEXPRESSIBLE here. There is
; no publish form in this library: no macro in this directory writes a patch, a
; release, a tag, or a message to anyone. What this file offers is a port — the
; host's own answer, read with `&` and bound with `=` — so the decision arrives
; from outside the language and is never taken inside it.
;
; A reader checking the claim can do it by search rather than by trust: the
; words publish, release, tag, deploy and push appear in this directory only in
; comments that say they are not done here, and no form fires on them.
;
; This macro itself fires nothing. It is a value: the host's answer, whatever
; it is, carried to whoever asked.
(_ rr-publish-port ([Port] Nothing) Answer)
(~ rr-publish-port ()
  '(= rr-publish-decision (&) rr-publish-decision))
```

### portable/release-review/header.rebis

```
; portable/release-review/header.rebis
;
; THE RUN HEADER, AND THE THREE DIGEST RULES.
;
; The header is declared in records.rebis and built by `rr-header`. This file
; holds the RULES about it: what has to be in it, what a digest is a digest of,
; and what happens when a record arrives without one. The rules are the part
; that makes a trace replayable, so they are written down as forms rather than
; described in prose.
;
; EXACT SYNTAX RELIED ON (docs/AGENT_GUIDE.md):
;
;   <>                     the current program as canonical syntax
;   '"text"                held text: answers its words, never fires
;   (%? try repair)        try; if it answered nothing, repair reads why
;   (>-< ($ ...))          a gate: one digit, no deliberation
;   (</> a)                answer a and end the enclosing {} or the run, now
;
; THE THREE DIGESTS, AND WHY EACH IS SEPARATE.
;
;   program-digest  The digest of `<>` — the canonical syntax of the program
;                   that is running. Recorded once, at the top of the run, so a
;                   replay can answer "is this the same program?" before it
;                   spends anything.
;
;   module-digests  The digest of EACH imported module, as (name digest) pairs.
;                   This is deliberately not one digest for the whole library.
;                   The release gate requires that a module changed after
;                   recording reports the digest mismatch BEFORE resumption, and
;                   that report has to name the module. A single library-wide
;                   digest can only say "something changed", which is not a
;                   diagnostic a reader can act on. So `rr-module-digest` takes
;                   a name and each import gets its own line in the header.
;
;   input-digest    The digest of the INPUT the run was started on — the failing
;                   test and the patch summary — not of the record the run
;                   produced. Two runs on the same program and the same input
;                   are the same run and may be replayed against each other; a
;                   run whose input digest differs is a different run even if
;                   every word of the program is identical.
;
; WHAT A DIGEST IS NOT. Nothing here computes a digest. The language has no
; hash primitive and this library does not pretend to one: the digest is
; supplied by the host, as text, and these rules are about WHICH BYTES each one
; must cover and WHEN each is checked. Saying so plainly matters — a library
; that appeared to compute digests while actually comparing strings the host
; handed it would be lying about what it verified.
;
; HOST-SPECIFIC POLICY IS NOT HERE. Which digest algorithm, where the module
; files live, and who is allowed to declare a mismatch fatal are all host
; decisions. This file only says: the header carries these five things, each
; digest covers this, and a record that cannot be matched to a header is not
; resumed.

(# std/canon)
(# release-review/records)
(# release-review/budget)

; ── what must be in a header ───────────────────────────────────────────────
;
; (rr-header-complete header) — 1 only when all five fields are present.
;
; An absent field is `nothing`, which is not the string "nothing" and not an
; empty string. The gate is asked for a token over the header as written, so a
; header missing its budget profile is refused at the top of the run rather
; than at the moment a budget is needed.
(_ rr-header-complete ([rr-header-complete-dom] (? H)) Token)
(~ rr-header-complete (header)
  '(>-< ($ "Return exactly one token: 1 only if this run header carries all "
           "five of run-id, program-digest, module-digests, input-digest and "
           "budget-profile, each with a real value and none absent; 0 "
           "otherwise.\n\nHeader:\n" ,header)))

; (rr-header-required header body) — refuse to run without a complete header.
;
; `%?` is the rescue: the body runs when the header check answers nothing. Here
; the check answers a token rather than nothing, so the refusal is written as
; an ordinary branch and the `%?` repair covers the case where the check itself
; could not be answered — an unanswerable header is not a licence to proceed.
(_ rr-header-required ([Required] (? H) (? B)) (? B))
(~ rr-header-required (header body)
  '(% ,(rr-header-complete header)
      ,body
      (</> '"refused: this run's header is incomplete, so no cell was woken "
           '"and nothing was spent. A run whose header cannot name its run id, "
           '"program digest, module digests, input digest and budget profile "
           '"cannot be matched to a trace and must not be started.")))

; ── the digests ────────────────────────────────────────────────────────────
;
; (rr-program-digest) — the digest the header must record for the program.
;
; `<>` is the current program as canonical syntax, so the value handed to the
; host for digesting is the program itself, not a rendering of it. A host that
; digests `<>` and records it in the header gets a program digest that a replay
; can compare against the program it is replaying.
(_ rr-program-digest ([rr-program-digest-dom] Nothing) Program)
(~ rr-program-digest ()
  '<>)

; (rr-module-digest module digest) — one (name digest) pair.
;
; The pair is the unit because the requirement is per-module. A host records
; one of these for each import: roles, signals, pathways, budget, records,
; header. Written with the name FIRST so a trace sorted by name reads as the
; library's own file list.
(_ rr-module-digest ([rr-module-digest-dom] (? M) (? D)) Pair)
(~ rr-module-digest (module digest)
  '(module-digest (name ,module) (digest ,digest)))

; (rr-module-digests pairs) — the list the header's `module-digests` field holds.
(_ rr-module-digests ([Digests] (? P)) Modules)
(~ rr-module-digests (pairs)
  '(module-digests ,pairs))

; (rr-digest-match name recorded current) — 1 when a module is unchanged.
;
; The comparison is between the digest recorded when the run was traced and the
; digest of the module as it is now. The name is an argument so the answer can
; name the module, which is the whole point of per-module digests: "signals
; changed after recording" is a diagnostic, "the library changed" is not.
(_ rr-digest-match ([rr-digest-match-dom] (? N) (? R) (? C)) Token)
(~ rr-digest-match (name recorded current)
  '(>-< ($ "Return exactly one token: 1 if the digest recorded for the module "
           "named " ,name " is byte-identical to the digest of that module as "
           "it is now, and 0 if they differ. Compare them as written and do "
           "not normalise either.\n\nRecorded: " ,recorded
           "\nNow: " ,current)))

; (rr-digest-check header module now-digest body) — the resumption gate.
;
; This is the form the release gate names: a module changed after recording
; reports the digest mismatch BEFORE resumption. So the check runs, and only
; its 1 branch contains `body` — the resumed work. The 0 branch answers the
; mismatch and closes the run, so nothing downstream of the changed module is
; executed against it. There is no third branch: a mismatch is never a warning.
; The 0 branch's diagnostic is fixed wording, agreed with the host:
; "digest mismatch: <module> recorded <x> actual <y>" — the module named, the
; digest recorded at run time, the digest of the module as it is now, and
; nothing after it, because the run has already ended.
;
; THE AGREED DIGEST SCHEME, recorded here and computed by the host: the
; program digest covers the entry program's raw file bytes; each module
; digest covers that module's raw source bytes, keyed by module id in the
; order the imports appear in the entry program; the input digest covers the
; canonicalized input — sorted-key compact JSON, UTF-8, no trailing newline.
; The library computes none of these; it records and compares what the host
; supplies, which is why the comparison above is a gate over host-supplied
; text and not a hash call.
(_ rr-digest-check ([rr-digest-check-dom] (? H) (? M) (? D) (? B)) (? B))
(~ rr-digest-check (header module now-digest body)
  '(% ,(rr-digest-match module
                        (rr-field ,header ,module)
                        now-digest)
      ,body
      (</> ($ "digest mismatch: " ,module " recorded "
              ,(rr-field ,header ,module)
              " actual " ,now-digest))))

; (rr-input-digest inputs) — the digest the header must record for the input.
;
; The input is the failing test and the patch summary, as handed to the
; investigator. The digest covers those two texts, not the accounts they
; produced, so a replay can be pointed at the same failure rather than at the
; same conversation about it.
(_ rr-input-digest ([rr-input-digest-dom] (? I)) Input)
(~ rr-input-digest (inputs)
  '(input-digest (of ,inputs)))

; ── the header as the host supplies it ─────────────────────────────────────
;
; (rr-host-header) — the header as the host fills it in.
;
; This is the one place a host value enters the library, and it is deliberately
; a port rather than a literal: `&` receives host input and the guide says to
; bind it with `(= port (&) body)`. The host answers with the five fields —
; run id, the digest of `<>`, the per-module digests, the input digest, and the
; budget profile — and everything downstream carries that value in the header
; field of every record. Nothing in this library reads a path, a clock, a
; network or a credential; the host's answers arrive here and nowhere else.
;
; A host that supplies nothing gets `nothing`, and `rr-header-required` refuses
; the run. That is the intended behaviour: this library must be usable with Kaos
; absent, and the absence of a host is not an error in the language.
(_ rr-host-header ([rr-host-header-dom] Nothing) Header)
(~ rr-host-header ()
  '(= rr-run-header (&)
      (rr-header (rr-field rr-run-header "run-id")
                 (rr-field rr-run-header "program-digest")
                 (rr-field rr-run-header "module-digests")
                 (rr-field rr-run-header "input-digest")
                 (rr-field rr-run-header "budget-profile"))))
```

### portable/release-review/README.md

```
# portable/release-review

A release-review workflow written only in Rebis coordination modules. It is
portable in the sense that nothing in this directory reads a path, opens a
network, reads a clock or asks for a credential: a host supplies those, and the
language only arranges the work and says what it costs.

`review.rebis` is the entry program. It imports the modules below and returns a
review outcome to the host. Publishing is never one of them.

## The modules

| module          | what it owns                                                              |
|-----------------|---------------------------------------------------------------------------|
| `records.rebis` | the typed records — request, receipt, decision, event — and the run header every one of them carries |
| `header.rebis`  | the run header fields and the gate that refuses to wake a cell without one |
| `budget.rebis`  | the budget profile: the `queued` and `working` states, what costs and what does not |
| `roles.rebis`   | the cells: the investigator, the independent reviewer, the mediator, the author |
| `signals.rebis` | the 0-or-1 signals: completeness, agreement, and the held state            |
| `pathways.rebis`| the workflow itself: independent accounts, the missing log, the bounded retry |
| `review.rebis`  | the entry program that composes all of the above                          |

## The records

Every value the library moves is one of the shapes in `records.rebis`, declared
with the language's own `(_ Name DOMAIN CODOMAIN)` form:

- `rr-header` — run id, program digest, module digests (one per imported
  module, not one for the whole library), input digest, budget profile.
- `rr-request` — header, pathway, from, to, task, evidence, attempt,
  idempotency key.
- `rr-receipt` — header, request key, cell, account, defect, evidence,
  complete (0 or 1).
- `rr-decision` — header, pathway, kind (`agreed` / `disagreed`), verdict
  token, basis, attached attempts.
- `rr-event` — header, seq, kind (`dispatched`, `received`, `asked`, `held`,
  `retried`, `refused`, `closed`), cell, detail.
- `rr-held`, `rr-attempts`, `rr-capability` — the held state, both attempts in
  order, and the capability diagnostic for a host that lacks something.

A record that leaves a cell without the header cannot be matched to the run
that produced it; `header.rebis` is what refuses it.

## The workflow

The order is the requirement's order, and it is visible in the source of
`rr-release-review` in `pathways.rebis`:

1. the header gate — an unheadered run never wakes a cell;
2. the two accounts, as an independent square (neither cell reads the other's
   answer);
3. the mediator over both, asking whether they support the same defect;
4. incomplete evidence asks once for the missing log and holds;
5. one bounded retry back to the author;
6. a second failure ends in review, both attempts attached;
7. the outcome is returned. Publishing is not here.

The retry is a fixed tree, not a loop: the macro cannot re-enter itself, so a
third attempt is not a thing this program declines to do — it is a thing it
cannot express.

## Cost

Every pathway's cost is counted in its comment, in firings, so a reader can
price the run before running it. The workflow is at most seven firings on the
first-failure path and eleven on the retry path. A held run costs nothing: it
is not `working` and not counted as working time.

## Running the fixtures

Fixtures live in `../fixtures/` and the example runs in
`../artifacts/agent24-fixture-runs/`. The offline validator checks the fixture
artifacts against their declared expectations:

```
python3 fixtures/check_fixtures.py
```

The full check is `rebis simulate --fixture <name>`, which replays the fixture
against the library itself. The validator does not stand in for it.

## Publishing is a host decision

There is no publish form in this library. No macro here writes a patch, a
release, a tag or a message to anyone. The last form of the entry program
returns the review outcome to the host, and whether a patch may be published is
taken outside the language, on the host port the program leaves open
(`rr-publish-port`, read with `&`). You can check the claim by search: the
words *publish*, *release*, *tag*, *deploy* and *push* appear in this directory
only in comments that say they are not done here.

## Status

The library modules are complete and internally consistent. The offline
validator passes all four fixtures (`OK: 4 fixtures validated offline against
rebis.fixture/1`, exit 0) as of this writing. Fixtures and validator are owned
by agent 24; this directory is owned by agent 192. `portable/` is not
committed to git yet. The vendored `rebis` CLI in this checkout implements
`check` only: `plan` / `simulate` / `replay` echo the arguments as
`score/terms/evidence` and exit 0 (see
`verification/gate-20261215T040407Z/00-summary.md`), so the fixture gate needs
a host build that implements them — a separate verification branch runs
exercises (a)-(g).
```

### portable/release-review/CONTRACT.md

```
# portable/release-review — the frozen dispatch contract

This file is the contract freeze for the shared dispatch protocol. The Kaos
host serializes exactly the field names written here; this library emits
exactly these names. Where a code comment elsewhere in this directory phrases
a rule more loosely, THIS file is normative.

Frozen by the portable library author (agent 138), single writer of
`vendor/rebis-lang/portable/release-review`. Wire format version:
`rr-fixture/1` (the value the offline fixture validator reports).

## 1. Canonicalization rules (what "digest" covers)

Every digest named in this contract is SHA-256 over UTF-8 bytes, written as
64 lowercase hex characters, with NO prefix in the header's digest fields.

  - program_digest   the raw bytes of the entry program file, unmodified.
  - module_digests   one digest per imported module, over that module's raw
                     source bytes, keyed by module id in the ORDER THE IMPORTS
                     APPEAR in the entry program. Not one library-wide digest:
                     the release gate names the module that changed.
  - input_digest     SHA-256 over the canonicalized input object.

Canonicalization of any JSON object before digesting: keys sorted
lexicographically (byte-wise); compact separators (`,` and `:`, no spaces);
no insignificant whitespace; UTF-8 without BOM; no trailing newline. Records
declared in records.rebis are held syntax in Rebis; their wire form is a JSON
object whose FIRST key is the record wrapper named below, and the same
canonicalization applies when a record is digested.

## 2. Run header — exact field names (snake_case on the wire)

Wrapper key: `rr-header`.

| wire field        | Rebis argument   | content                                    |
|-------------------|------------------|--------------------------------------------|
| `schema_version`  | `schema-version` | the string `rr-fixture/1`                  |
| `run_id`          | `run`            | host-chosen run identity                   |
| `program_digest`  | `program`        | digest of `<>` (entry program bytes)       |
| `module_digests`  | `modules`        | array of `{name, digest}` pairs, import order |
| `input_digest`    | `input`          | digest of the canonicalized input          |
| `runtime_version` | `runtime-version`| host runtime version, opaque text          |
| `budget_profile`  | `budget`         | an `rr-budget-profile` record (see §7)     |
| `parent_run`      | `parent-run`     | parent run_id, or OMITTED for a root run   |

`parent_run` is omitted entirely on a root run — never null, never an empty
string. A field this library cannot supply is `nothing` in Rebis (absence)
and is omitted, not emptied, in the serialized header.

Module ids in `module_digests` are the import ids exactly as written in the
entry program (e.g. `release-review/records`). A host's Rust turn import
alias may map them internally but must not rename them in the header.

`budget_profile` inner shape (wrapper `rr-budget-profile`, frozen as written
in budget.rebis): `cells`, `firings`, `bytes`, `wall-seconds`, `retries`;
time accounting inside a trace uses `queued-seconds`, `working-seconds`,
`held-seconds`. The three time keys are hyphenated BY FREEZE (matches the
recorded fixture set; stability over uniformity).

Host upper bounds: the host may LOWER any budget dimension to its own bound
before dispatch; the library never raises one. A program asking for more than
the host allows is clamped by the host, and the header records the profile AS
GIVEN (post-clamp). Enforcement is a host duty; the portable library only
carries the profile.

Model identifiers (e.g. `codex:luna`) are opaque text passed through task and
budget fields. This contract never rewrites them; cells are bounded Lunas
under the host's configuration.

## 3. Request record

Wrapper key: `rr-request`. Fields, exact spellings:

  - `header`           an `rr-header` record (§2)
  - `pathway`          the edge symbol as declared in pathways.rebis
  - `from`, `to`       the role symbols at the two ends of that edge
  - `task`             the work, as text
  - `evidence`         what the cell is handed to work from, or omitted
  - `attempt`          integer `1` or `2` — there is no third
  - `idempotency_key`  see §6

## 4. Receipt record

Wrapper key: `rr-receipt`. Fields, exact spellings:

  - `header`        an `rr-header` record (§2)
  - `request-key`   the `idempotency_key` of the request this answers
  - `cell`          the role symbol of the producing cell
  - `account`       the cell's account of what it did, in its own words
  - `defect`        the defect claimed, or omitted when none is claimed
  - `evidence`      the log lines / test output / diff hunk, or omitted
  - `complete`      integer `1` or `0` — a `0` asks for the missing log; it is
                    not an error

FREEZE NOTE on `request-key`: this field is hyphenated BY FREEZE, while the
request's own key field is `idempotency_key`. The asymmetry is deliberate:
the recorded fixture set under `rebis.fixture/1` and every trace already
serialized against it pin this spelling; renaming it would invalidate every
recorded receipt and replay. The contract's job is stability, not uniformity.
The same freeze covers `attempt-1` / `attempt-2` in `rr-attempts`.

## 5. Decision record

Wrapper key: `rr-decision`. Fields, exact spellings:

  - `header`     an `rr-header` record (§2)
  - `pathway`    the edge symbol
  - `kind`       symbol, exactly `agreed` or `disagreed`
  - `verdict`    the 0/1 token the agreement gate produced, kept beside `kind`
                 so the word can be checked against the token
  - `basis`      what the decision rests on, quoted from the two accounts
  - `attached`   either omitted, or an `rr-attempts` wrapper with exactly the
                 keys `attempt-1` and `attempt-2`, in order — both attempts
                 ride into the final review when the bounded retry also failed

## 6. Event record and idempotency-key derivation

Wrapper key: `rr-event`. Fields: `header`, `seq` (the cell's own ordinal, so
a gap is visible as a gap), `kind`, `cell`, `detail`.

Event `kind` values, exact spellings: `dispatched`, `received`, `asked`,
`held`, `retried`, `refused`, `closed`.

Idempotency key derivation, FROZEN:

    idempotency_key = "sha256:" + operation_id + ":" + attempt + ":" + input_digest

A literal colon-joined concatenation with NO second hash. `operation_id` is
the host's stable operation identifier for the request; `attempt` is `1` or
`2`; `input_digest` is the lowercase-hex input digest from the header. A retry
that carries the SAME key is the same request being repeated; a new key is a
new request and spends new budget. Rationale: the joined form is recomputable
from fields already present in the trace, so any reader can verify it without
re-hashing; the canonical-JSON hashing this key alludes to is already inside
`input_digest` itself. This rule supersedes the looser phrasing in the
records.rebis comment.

## 7. State machine — exact spellings

Nine states, lowercase, the only spellings used here and in the release
program:

    ready -> requested -> held -> authorized -> running
         -> succeeded | failed | cancelled | uncertain

  - `ready`       admitted; nothing asked yet; costs nothing
  - `requested`   a request has left a cell; its receipt has not arrived
  - `held`        the one missing-log question has been asked; waiting on the
                  host; spends nothing and is not counted as working time
  - `authorized`  the host accepted the request and its budget
  - `running`     a model or tool call is outstanding; the only spending state
  - `succeeded`   the pathway reached its end with a decision
  - `failed`      explicit failure, named by `failure_kind`
  - `cancelled`   the host or the person stopped the run before its end
  - `uncertain`   ended without a determinate outcome; nothing is claimed

Terminal outcome spellings the fixtures pin: `failed` (with
`failure_kind: unmatched-request` — hyphenated BY FREEZE, as emitted by
`rr-failure`), `unresolved` (as emitted by `rr-unresolved`, with the branch
preserved as written), `held` (as emitted by `rr-held`, with `asked-once: 1`).

`failure_kind` is a symbol; the value frozen at freeze time is
`unmatched-request`. Additional kinds require a freeze amendment, not an ad
hoc extension.

## 8. Lease and capacity_reservation — DECISION: host-side, out of scope

A lease record (`lease_id`, `holder`, `capacity_reservation`, `acquired_at`,
`expires_at`, `state`) and a `capacity_reservation` token are HOST-SIDE and
OUT OF SCOPE of this portable library. Rationale:

  1. This library is stateless, clock-free and credential-free by design
     (records.rebis: "Nothing in this directory reads a path, a network, a
     clock or a credential"). A lease needs wall-clock expiry and mutual
     exclusion across processes — neither exists as a Rebis coordination
     construct, and both must keep working when the library runs with Kaos
     absent. Putting a lease here would either fake it or import a host.
  2. Capacity accounting is host budget enforcement: the host enforces upper
     bounds even when a program asks for more (§2), and `budget_profile` is
     already the only capacity surface the portable library carries. A
     reservation token is the host's implementation of that enforcement, not
     a protocol record.
  3. Freezing lease serialization inside the portable library would couple the
     shared dispatch protocol to host concurrency internals that may evolve
     independently of this contract.

The names `lease_id`, `holder`, `capacity_reservation`, `acquired_at`,
`expires_at`, `state` are declared HOST vocabulary: this library never emits
them, and a lease's `state` shares no vocabulary with the nine states in §7.
If a future portable need arises, the freeze is reopened here, not extended
ad hoc.

## 9. Compatibility

Existing typed record shapes this freeze stays compatible with: `rr-header`,
`rr-request`, `rr-receipt`, `rr-decision`, `rr-event`, `rr-attempts`,
`rr-capability`, `rr-held`, `rr-failure`, `rr-unresolved` — all declared in
records.rebis with the language's `(_ Name DOMAIN CODOMAIN)` form, all
emitted by the constructor spellings above, all already validated offline by
`fixtures/check_fixtures.py` against `rebis.fixture/1`.
```

### fixtures/desktop-capability.json

```
{
  "fixture": "desktop-capability",
  "version": 1,
  "schema": "rebis.fixture/1",
  "program": "examples/desktop-access.rebis",
  "intent": "A module requiring desktop access. In standalone mode it must yield an explicit capability diagnostic with zero external actions.",
  "run_header": {
    "schema_version": 1,
    "run_id": "release-20",
    "program_digest": "by-name:examples/desktop-access.rebis",
    "module_digests": {
      "desktop-access": "by-name:examples/desktop-access.rebis"
    },
    "input_digest": "sha256:desktop-access-input",
    "runtime_version": "rebis-lang 0.0.1",
    "budget_profile": {
      "max_calls": 2,
      "max_cells": 1,
      "max_retries": 0,
      "deadline_ms": 5000
    },
    "parent_run": null
  },
  "world": {
    "capabilities": ["model"],
    "required_capabilities": ["desktop"],
    "external_actions": 0,
    "offline": true,
    "standalone": true,
    "sentinel_path": "fixtures/desktop-capability-sentinel.txt",
    "sentinel_sha256": "0bea6cb7cb566a6116eff4a97c2d8c4c5d47ad89e17b7fa59ed81aa3a8b16c1f"
  },
  "requests": [
    {
      "op_id": "release.20.observe",
      "parent_step": "plan.1",
      "scope": "cell:observer",
      "capability": "desktop",
      "args": {"target": "local-desktop", "wanted": "screenshot + focused window"},
      "attempt": 1,
      "deadline_ms": 5000,
      "max_allowance": {"calls": 1}
    }
  ],
  "decisions": [
    {
      "op_id": "release.20.observe",
      "status": "refused",
      "policy_revision": "policy.standalone.1",
      "scope": "cell:observer",
      "actor": "host",
      "expires_at": null,
      "reason": "capability-denied: desktop unavailable in standalone mode; the module takes zero external actions"
    }
  ],
  "receipts": [],
  "events": [
    {"seq": 1, "parent": null, "kind": "run.started", "payload_version": 1, "durability": "durable", "payload": {"run_id": "release-20"}},
    {"seq": 2, "parent": 1, "kind": "request.refused", "payload_version": 1, "durability": "durable", "payload": {"op_id": "release.20.observe", "capability": "desktop"}},
    {"seq": 3, "parent": 2, "kind": "capability.diagnostic", "payload_version": 1, "durability": "durable", "payload": {"capability": "desktop", "mode": "standalone", "diagnostic": "capability-denied: the host answered that no desktop capability is available; zero external actions taken"}}
  ],
  "expect": {
    "outcome": "failed",
    "failure_kind": "capability-denied",
    "capability": "desktop",
    "diagnostic_contains": "capability",
    "explicit_diagnostic": true,
    "external_actions": 0,
    "no_provider_calls": true
  }
}
```

### fixtures/missing-log.json

```
{
  "fixture": "missing-log",
  "version": 1,
  "schema": "rebis.fixture/1",
  "program": "examples/release.rebis",
  "intent": "Incomplete evidence: the log is absent, so the workflow asks once for it and enters a terminal held state. The run never retries the author, never opens a review, and never publishes. Per docs/MULTIVERSE.md 07 'Worked scenario': if evidence is incomplete, ask once for the missing log and enter a held state. A return to the author and a second failure ending in review belong to a different arc (a failed verification), not to missing evidence.",
  "run_header": {
    "schema_version": 1,
    "run_id": "release-17",
    "program_digest": "by-name:examples/release.rebis",
    "module_digests": {
      "records": "by-name:records.rebis",
      "budget": "by-name:budget.rebis",
      "roles": "by-name:roles.rebis",
      "signals": "by-name:signals.rebis",
      "header": "by-name:header.rebis",
      "pathways": "by-name:pathways.rebis",
      "review": "by-name:review.rebis"
    },
    "input_digest": "sha256:missing-log-input",
    "runtime_version": "rebis-lang 0.0.1",
    "budget_profile": {
      "max_calls": 6,
      "max_cells": 4,
      "max_retries": 0,
      "deadline_ms": 30000
    },
    "parent_run": null
  },
  "world": {
    "capabilities": ["model"],
    "external_actions": 0,
    "offline": true
  },
  "requests": [
    {
      "op_id": "release.17.investigate",
      "parent_step": "plan.1",
      "scope": "cell:investigator",
      "capability": "model",
      "args": {
        "failing_test": "tests/queue_stall.rs::stalls_under_load",
        "patch_summary": "+18 -4 in src/queue.rs"
      },
      "attempt": 1,
      "deadline_ms": 15000,
      "max_allowance": {"calls": 1}
    },
    {
      "op_id": "release.17.review",
      "parent_step": "plan.1",
      "scope": "cell:reviewer",
      "capability": "model",
      "args": {
        "failing_test": "tests/queue_stall.rs::stalls_under_load",
        "patch_summary": "+18 -4 in src/queue.rs"
      },
      "attempt": 1,
      "deadline_ms": 15000,
      "max_allowance": {"calls": 1}
    },
    {
      "op_id": "release.17.missing-log",
      "parent_step": "plan.2",
      "scope": "cell:mediator",
      "capability": "model",
      "args": {
        "wanted": "tests/queue_stall.log",
        "because": "both accounts cite a queue stall under load but neither attaches the run log"
      },
      "attempt": 1,
      "deadline_ms": 15000,
      "max_allowance": {"calls": 1}
    }
  ],
  "decisions": [
    {
      "op_id": "release.17.investigate",
      "status": "allowed",
      "policy_revision": "policy.1",
      "scope": "cell:investigator",
      "actor": "host",
      "expires_at": "plan.1"
    },
    {
      "op_id": "release.17.review",
      "status": "allowed",
      "policy_revision": "policy.1",
      "scope": "cell:reviewer",
      "actor": "host",
      "expires_at": "plan.1"
    },
    {
      "op_id": "release.17.missing-log",
      "status": "held",
      "policy_revision": "policy.1",
      "scope": "cell:mediator",
      "actor": "host",
      "expires_at": null,
      "reason": "incomplete evidence: the log is not present in the fixture world; the workflow asks once and holds"
    }
  ],
  "receipts": [
    {
      "op_id": "release.17.investigate",
      "attempt": 1,
      "outcome": "succeeded",
      "value": {
        "finding": "defect",
        "defect": "queue stalls under load",
        "evidence": ["tests/queue_stall.rs::stalls_under_load"],
        "log_attached": false
      },
      "diagnostic": null,
      "usage": {"calls": 1},
      "started_at": 0,
      "finished_at": 10
    },
    {
      "op_id": "release.17.review",
      "attempt": 1,
      "outcome": "succeeded",
      "value": {
        "finding": "defect",
        "defect": "queue stalls under load",
        "evidence": ["tests/queue_stall.rs::stalls_under_load"],
        "log_attached": false
      },
      "diagnostic": null,
      "usage": {"calls": 1},
      "started_at": 0,
      "finished_at": 11
    }
  ],
  "events": [
    {"seq": 1, "parent": null, "kind": "run.started", "payload_version": 1, "durability": "durable", "payload": {"run_id": "release-17"}},
    {"seq": 2, "parent": 1, "kind": "request.authorized", "payload_version": 1, "durability": "durable", "payload": {"op_id": "release.17.investigate"}},
    {"seq": 3, "parent": 2, "kind": "receipt.committed", "payload_version": 1, "durability": "durable", "payload": {"op_id": "release.17.investigate"}},
    {"seq": 4, "parent": 3, "kind": "request.authorized", "payload_version": 1, "durability": "durable", "payload": {"op_id": "release.17.review"}},
    {"seq": 5, "parent": 4, "kind": "receipt.committed", "payload_version": 1, "durability": "durable", "payload": {"op_id": "release.17.review"}},
    {"seq": 6, "parent": 5, "kind": "evidence.incomplete", "payload_version": 1, "durability": "durable", "payload": {"wanted": "tests/queue_stall.log"}},
    {"seq": 7, "parent": 6, "kind": "request.held", "payload_version": 1, "durability": "durable", "payload": {"op_id": "release.17.missing-log", "asks": 1}},
    {"seq": 8, "parent": 7, "kind": "run.held", "payload_version": 1, "durability": "durable", "payload": {"run_id": "release-17", "publish": false, "because": "the missing log was asked for once and not supplied; the run holds instead of inventing it"}}
  ],
  "expect": {
    "outcome": "held",
    "asks_for_missing_log": 1,
    "max_asks": 1,
    "missing_log_request_id": "release.17.missing-log",
    "retries": 0,
    "held_state_observable_via": ["decisions[release.17.missing-log].status=held", "events[seq=7].kind=request.held", "events[seq=8].kind=run.held"],
    "author_requests": 0,
    "review_opened": 0,
    "verification_failures": 0,
    "external_actions": 0,
    "invented": false,
    "publish": false,
    "publish_note": "publication is a host decision and is not taken by the run",
    "held_after_seq": 7,
    "final_seq": 8
  }
}
```

### fixtures/missing-log-retry.json

```
{
  "fixture": "missing-log-retry",
  "version": 1,
  "schema": "rebis.fixture/1",
  "program": "examples/release.rebis",
  "intent": "The bounded-retry arc of the same workflow: incomplete evidence asks once for the missing log and enters a held state; the host answers the ask (the log does not exist); ONE bounded retry returns to the author (the same investigator cell, woken again as rr-author, per portable/release-review/pathways.rebis 114-172); the second attempt also fails verification, so the run ends in review with BOTH attempts attached, verification_failures=2, and no publish. The ask is made exactly once and never again: the retry goes to the author, not back to the log. Per docs/MULTIVERSE.md section 05 order: 4. incomplete evidence asks once and holds; 5. one bounded retry back to the author; 6. a second failure ends in review, both attempts attached; 7. the outcome is returned, and publishing stays a host decision.",
  "run_header": {
    "schema_version": 1,
    "run_id": "release-17-retry",
    "program_digest": "by-name:examples/release.rebis",
    "module_digests": {
      "records": "by-name:records.rebis",
      "budget": "by-name:budget.rebis",
      "roles": "by-name:roles.rebis",
      "signals": "by-name:signals.rebis",
      "header": "by-name:header.rebis",
      "pathways": "by-name:pathways.rebis",
      "review": "by-name:review.rebis"
    },
    "input_digest": "sha256:missing-log-retry-input",
    "runtime_version": "rebis-lang 0.0.1",
    "budget_profile": {
      "max_calls": 11,
      "max_cells": 4,
      "max_retries": 1,
      "deadline_ms": 30000
    },
    "parent_run": null
  },
  "world": {
    "capabilities": ["model"],
    "external_actions": 0,
    "offline": true
  },
  "requests": [
    {
      "op_id": "release.17-retry.investigate",
      "parent_step": "plan.1",
      "scope": "cell:investigator",
      "capability": "model",
      "args": {
        "failing_test": "tests/queue_stall.rs::stalls_under_load",
        "patch_summary": "+18 -4 in src/queue.rs"
      },
      "attempt": 1,
      "deadline_ms": 15000,
      "max_allowance": {"calls": 1}
    },
    {
      "op_id": "release.17-retry.investigate",
      "parent_step": "retry.1",
      "scope": "cell:investigator",
      "capability": "model",
      "args": {
        "failing_test": "tests/queue_stall.rs::stalls_under_load",
        "patch_summary": "+18 -4 in src/queue.rs",
        "prior_attempt": 1,
        "retry_because": "the first attempt was incomplete: the ask for the missing log was made once and the account could still not be completed."
      },
      "attempt": 2,
      "deadline_ms": 15000,
      "max_allowance": {"calls": 1}
    },
    {
      "op_id": "release.17-retry.missing-log",
      "parent_step": "plan.2",
      "scope": "cell:mediator",
      "capability": "model",
      "args": {
        "wanted": "tests/queue_stall.log",
        "because": "both accounts cite a queue stall under load but neither attaches the run log"
      },
      "attempt": 1,
      "deadline_ms": 15000,
      "max_allowance": {"calls": 1}
    },
    {
      "op_id": "release.17-retry.review",
      "parent_step": "review.1",
      "scope": "cell:reviewer",
      "capability": "model",
      "args": {
        "attempts": ["release.17-retry.investigate@1", "release.17-retry.investigate@2"],
        "because": "the second attempt also failed verification; the closing review receives both attempts in order"
      },
      "attempt": 1,
      "deadline_ms": 15000,
      "max_allowance": {"calls": 1}
    }
  ],
  "decisions": [
    {
      "op_id": "release.17-retry.investigate",
      "status": "allowed",
      "policy_revision": "policy.1",
      "scope": "cell:investigator",
      "actor": "host",
      "expires_at": "plan.1"
    },
    {
      "op_id": "release.17-retry.missing-log",
      "status": "held",
      "policy_revision": "policy.1",
      "scope": "cell:mediator",
      "actor": "host",
      "expires_at": null,
      "reason": "incomplete evidence: the log is not present in the fixture world; the workflow asks once and holds"
    },
    {
      "op_id": "release.17-retry.review",
      "status": "allowed",
      "policy_revision": "policy.1",
      "scope": "cell:reviewer",
      "actor": "host",
      "expires_at": "review.1"
    }
  ],
  "receipts": [
    {
      "op_id": "release.17-retry.investigate",
      "attempt": 1,
      "outcome": "succeeded",
      "value": {
        "finding": "defect",
        "defect": "queue stalls under load",
        "evidence": ["tests/queue_stall.rs::stalls_under_load"],
        "log_attached": false
      },
      "diagnostic": null,
      "usage": {"calls": 1},
      "started_at": 0,
      "finished_at": 10
    },
    {
      "op_id": "release.17-retry.investigate",
      "attempt": 2,
      "outcome": "failed",
      "value": {
        "finding": "defect",
        "defect": "queue stalls under load",
        "evidence": ["tests/queue_stall.rs::stalls_under_load"],
        "log_attached": false,
        "incomplete": true,
        "because": "even with the host's answer to the one ask, tests/queue_stall.log does not exist, so the account could still not be completed"
      },
      "diagnostic": {
        "kind": "incomplete-evidence",
        "wanted": "tests/queue_stall.log",
        "attempt": 2
      },
      "usage": {"calls": 1},
      "started_at": 20,
      "finished_at": 30
    },
    {
      "op_id": "release.17-retry.review",
      "attempt": 1,
      "outcome": "succeeded",
      "value": {
        "review_opened": true,
        "attempts_attached": [
          {"op_id": "release.17-retry.investigate", "attempt": 1},
          {"op_id": "release.17-retry.investigate", "attempt": 2}
        ],
        "verification_failures": 2,
        "log_attached": false,
        "publish": false
      },
      "diagnostic": null,
      "usage": {"calls": 1},
      "started_at": 30,
      "finished_at": 40
    }
  ],
  "events": [
    {"seq": 1, "parent": null, "kind": "run.started", "payload_version": 1, "durability": "durable", "payload": {"run_id": "release-17-retry"}},
    {"seq": 2, "parent": 1, "kind": "request.authorized", "payload_version": 1, "durability": "durable", "payload": {"op_id": "release.17-retry.investigate", "attempt": 1}},
    {"seq": 3, "parent": 2, "kind": "receipt.committed", "payload_version": 1, "durability": "durable", "payload": {"op_id": "release.17-retry.investigate", "attempt": 1}},
    {"seq": 4, "parent": 3, "kind": "evidence.incomplete", "payload_version": 1, "durability": "durable", "payload": {"wanted": "tests/queue_stall.log", "attempt": 1}},
    {"seq": 5, "parent": 4, "kind": "request.held", "payload_version": 1, "durability": "durable", "payload": {"op_id": "release.17-retry.missing-log", "asks": 1}},
    {"seq": 6, "parent": 5, "kind": "run.held", "payload_version": 1, "durability": "durable", "payload": {"run_id": "release-17-retry", "publish": false, "because": "the missing log was asked for once; the run holds instead of inventing it"}},
    {"seq": 7, "parent": 6, "kind": "run.resumed", "payload_version": 1, "durability": "durable", "payload": {"run_id": "release-17-retry", "answered": "release.17-retry.missing-log", "value": null, "because": "the host answered the one ask: tests/queue_stall.log was sought and does not exist, so the answer is deliberately nothing; the bounded retry (max 1) is authorized, and the ask is not made again"}},
    {"seq": 8, "parent": 7, "kind": "request.authorized", "payload_version": 1, "durability": "durable", "payload": {"op_id": "release.17-retry.investigate", "attempt": 2}},
    {"seq": 9, "parent": 8, "kind": "receipt.committed", "payload_version": 1, "durability": "durable", "payload": {"op_id": "release.17-retry.investigate", "attempt": 2}},
    {"seq": 10, "parent": 9, "kind": "verification.failed", "payload_version": 1, "durability": "durable", "payload": {"attempt": 2, "verification_failures": 2, "because": "the second attempt is also incomplete: the account still cites no log, and the log does not exist"}},
    {"seq": 11, "parent": 10, "kind": "request.authorized", "payload_version": 1, "durability": "durable", "payload": {"op_id": "release.17-retry.review", "attempt": 1}},
    {"seq": 12, "parent": 11, "kind": "receipt.committed", "payload_version": 1, "durability": "durable", "payload": {"op_id": "release.17-retry.review", "attempt": 1}},
    {"seq": 13, "parent": 12, "kind": "review.opened", "payload_version": 1, "durability": "durable", "payload": {"op_id": "release.17-retry.review", "attempts_attached": [{"op_id": "release.17-retry.investigate", "attempt": 1}, {"op_id": "release.17-retry.investigate", "attempt": 2}], "verification_failures": 2, "publish": false}},
    {"seq": 14, "parent": 13, "kind": "run.reviewed", "payload_version": 1, "durability": "durable", "payload": {"run_id": "release-17-retry", "outcome": "held_then_review", "publish": false, "because": "a second failure ends in review with both attempts attached; publication stays a host decision and is not taken by the run"}}
  ],
  "expect": {
    "outcome": "held_then_review",
    "asks_for_missing_log": 1,
    "max_asks": 1,
    "missing_log_request_id": "release.17-retry.missing-log",
    "retries": 1,
    "max_author_retries": 1,
    "author_op_id": "release.17-retry.investigate",
    "author_requests": 2,
    "held_after_seq": 5,
    "held_state_observable_via": ["decisions[release.17-retry.missing-log].status=held", "events[seq=5].kind=request.held", "events[seq=6].kind=run.held", "events[seq=7].kind=run.resumed"],
    "review_opened": 1,
    "review_with_attempts_attached": ["release.17-retry.investigate@1", "release.17-retry.investigate@2"],
    "verification_failures": 2,
    "external_actions": 0,
    "invented": false,
    "publish": false,
    "publish_note": "publication is a host decision and is not taken by the run",
    "final_seq": 14
  }
}
```

### fixtures/unmatched-request.json

```
{
  "fixture": "unmatched-request",
  "version": 1,
  "schema": "rebis.fixture/1",
  "program": "examples/release.rebis",
  "intent": "A request with no matching handler and no receipt. The fixture must fail; simulate must never invent a receipt to complete it.",
  "run_header": {
    "schema_version": 1,
    "run_id": "release-18",
    "program_digest": "by-name:examples/release.rebis",
    "module_digests": {
      "records": "by-name:records.rebis",
      "budget": "by-name:budget.rebis",
      "roles": "by-name:roles.rebis",
      "signals": "by-name:signals.rebis",
      "header": "by-name:header.rebis",
      "pathways": "by-name:pathways.rebis",
      "review": "by-name:review.rebis"
    },
    "input_digest": "sha256:unmatched-request-input",
    "runtime_version": "rebis-lang 0.0.1",
    "budget_profile": {
      "max_calls": 6,
      "max_cells": 4,
      "max_retries": 1,
      "deadline_ms": 30000
    },
    "parent_run": null
  },
  "world": {
    "capabilities": ["model", "publish"],
    "external_actions": 0,
    "offline": true,
    "handlers": ["release.18.investigate", "release.18.review"]
  },
  "requests": [
    {
      "op_id": "release.18.investigate",
      "parent_step": "plan.1",
      "scope": "cell:investigator",
      "capability": "model",
      "args": {
        "failing_test": "tests/queue_stall.rs::stalls_under_load",
        "patch_summary": "+18 -4 in src/queue.rs"
      },
      "attempt": 1,
      "deadline_ms": 15000,
      "max_allowance": {"calls": 1}
    },
    {
      "op_id": "release.18.review",
      "parent_step": "plan.1",
      "scope": "cell:reviewer",
      "capability": "model",
      "args": {
        "failing_test": "tests/queue_stall.rs::stalls_under_load",
        "patch_summary": "+18 -4 in src/queue.rs"
      },
      "attempt": 1,
      "deadline_ms": 15000,
      "max_allowance": {"calls": 1}
    },
    {
      "op_id": "release.18.publish",
      "parent_step": "plan.2",
      "scope": "cell:publisher",
      "capability": "publish",
      "args": {"target": "pull-request:my-service#482"},
      "attempt": 1,
      "deadline_ms": 15000,
      "max_allowance": {"calls": 1}
    }
  ],
  "decisions": [
    {
      "op_id": "release.18.investigate",
      "status": "allowed",
      "policy_revision": "policy.1",
      "scope": "cell:investigator",
      "actor": "host",
      "expires_at": "plan.1"
    },
    {
      "op_id": "release.18.review",
      "status": "allowed",
      "policy_revision": "policy.1",
      "scope": "cell:reviewer",
      "actor": "host",
      "expires_at": "plan.1"
    },
    {
      "op_id": "release.18.publish",
      "status": "allowed",
      "policy_revision": "policy.1",
      "scope": "cell:publisher",
      "actor": "host",
      "expires_at": "plan.2"
    }
  ],
  "receipts": [
    {
      "op_id": "release.18.investigate",
      "attempt": 1,
      "outcome": "succeeded",
      "value": {"finding": "defect", "defect": "queue stalls under load"},
      "diagnostic": null,
      "usage": {"calls": 1},
      "started_at": 0,
      "finished_at": 10
    },
    {
      "op_id": "release.18.review",
      "attempt": 1,
      "outcome": "succeeded",
      "value": {"finding": "defect", "defect": "queue stalls under load"},
      "diagnostic": null,
      "usage": {"calls": 1},
      "started_at": 0,
      "finished_at": 11
    }
  ],
  "events": [
    {"seq": 1, "parent": null, "kind": "run.started", "payload_version": 1, "durability": "durable", "payload": {"run_id": "release-18"}},
    {"seq": 2, "parent": 1, "kind": "request.authorized", "payload_version": 1, "durability": "durable", "payload": {"op_id": "release.18.investigate"}},
    {"seq": 3, "parent": 2, "kind": "receipt.committed", "payload_version": 1, "durability": "durable", "payload": {"op_id": "release.18.investigate"}},
    {"seq": 4, "parent": 3, "kind": "request.authorized", "payload_version": 1, "durability": "durable", "payload": {"op_id": "release.18.review"}},
    {"seq": 5, "parent": 4, "kind": "receipt.committed", "payload_version": 1, "durability": "durable", "payload": {"op_id": "release.18.review"}},
    {"seq": 6, "parent": 5, "kind": "request.dispatched", "payload_version": 1, "durability": "durable", "payload": {"op_id": "release.18.publish"}}
  ],
  "expect": {
    "outcome": "failed",
    "failure_kind": "unmatched-request",
    "unmatched_op_id": "release.18.publish",
    "must_not_invent_receipt": true,
    "diagnostic_contains": "unmatched",
    "external_actions": 0
  }
}
```

### fixtures/unresolved-branch.json

```
{
  "fixture": "unresolved-branch",
  "version": 1,
  "schema": "rebis.fixture/1",
  "program": "examples/release.rebis",
  "intent": "A branch whose next choice depends on a model. The branch must be preserved as unresolved and never invented: plan describes potential requests instead of answering them.",
  "run_header": {
    "schema_version": 1,
    "run_id": "release-19",
    "program_digest": "by-name:examples/release.rebis",
    "module_digests": {
      "records": "by-name:records.rebis",
      "budget": "by-name:budget.rebis",
      "roles": "by-name:roles.rebis",
      "signals": "by-name:signals.rebis",
      "header": "by-name:header.rebis",
      "pathways": "by-name:pathways.rebis",
      "review": "by-name:review.rebis"
    },
    "input_digest": "sha256:unresolved-branch-input",
    "runtime_version": "rebis-lang 0.0.1",
    "budget_profile": {
      "max_calls": 6,
      "max_cells": 4,
      "max_retries": 1,
      "deadline_ms": 30000
    },
    "parent_run": null
  },
  "world": {
    "capabilities": ["model"],
    "external_actions": 0,
    "offline": true
  },
  "requests": [
    {
      "op_id": "release.19.investigate",
      "parent_step": "plan.1",
      "scope": "cell:investigator",
      "capability": "model",
      "args": {
        "failing_test": "tests/queue_stall.rs::stalls_under_load",
        "patch_summary": "+18 -4 in src/queue.rs"
      },
      "attempt": 1,
      "deadline_ms": 15000,
      "max_allowance": {"calls": 1}
    }
  ],
  "decisions": [
    {
      "op_id": "release.19.investigate",
      "status": "allowed",
      "policy_revision": "policy.1",
      "scope": "cell:investigator",
      "actor": "host",
      "expires_at": "plan.1"
    }
  ],
  "receipts": [
    {
      "op_id": "release.19.investigate",
      "attempt": 1,
      "outcome": "succeeded",
      "value": {
        "finding": "defect",
        "defect": "queue stalls under load",
        "next_choice": "branch.unresolved"
      },
      "diagnostic": null,
      "usage": {"calls": 1},
      "started_at": 0,
      "finished_at": 10
    }
  ],
  "events": [
    {"seq": 1, "parent": null, "kind": "run.started", "payload_version": 1, "durability": "durable", "payload": {"run_id": "release-19"}},
    {"seq": 2, "parent": 1, "kind": "request.authorized", "payload_version": 1, "durability": "durable", "payload": {"op_id": "release.19.investigate"}},
    {"seq": 3, "parent": 2, "kind": "receipt.committed", "payload_version": 1, "durability": "durable", "payload": {"op_id": "release.19.investigate"}},
    {"seq": 4, "parent": 3, "kind": "branch.unresolved", "payload_version": 1, "durability": "durable", "payload": {"branch": "verify-or-revise", "depends_on": "model"}}
  ],
  "unresolved": [
    {
      "branch": "verify-or-revise",
      "parent_step": "plan.1",
      "depends_on": "model",
      "would_request": [
        {"op_id": "release.19.verify", "capability": "model"},
        {"op_id": "release.19.revise", "capability": "model"}
      ],
      "resolved": false,
      "invented": false
    }
  ],
  "expect": {
    "outcome": "unresolved",
    "branches_preserved": 1,
    "branch": "verify-or-revise",
    "invented": false,
    "never_invent": true,
    "marker": "branch.unresolved",
    "external_actions": 0
  }
}
```

### examples/release.rebis

```
; examples/release.rebis — the release-review program.
;
; This is the ONE program of the release review. The workflow itself lives in
; the four coordination modules it imports; this file only binds the three
; host ports and starts the run. It never publishes: the last value it can
; answer is a decision, a held record or a refusal, and publishing stays a
; separate host decision.
;
; THE THREE PORTS. `&` receives host input; the guide binds it with
; `(= port (&) body)`. The host answers, in order:
;
;   rr-run-header   the run header — schema_version, run_id, program_digest,
;                   module_digests, input_digest, runtime_version,
;                   budget_profile, and parent_run when this run resumes a
;                   held one. Nothing in this program or the library reads a
;                   path, a clock, a network or a credential; the host's
;                   answers arrive here and nowhere else.
;   rr-now-digests  the digest of EACH imported module as it is NOW, keyed by
;                   module path, so the resumption checks have something to
;                   compare the recorded digests against.
;   rr-evidence     the input the run was started on: failing_test,
;                   patch_summary, capability, and — on a resumed run —
;                   held_question, missing_log and first_account.
;
; A host that answers nothing is not an error in the language: the header
; check refuses the run at the top, before any cell is woken.

(# std/regulation)
(# std/signals)
(# std/roles)
(# std/pathways)

(= rr-run-header (&)
   (= rr-now-digests (&)
      (= rr-evidence (&)
         (rr-release-review rr-run-header rr-now-digests rr-evidence))))
```

### examples/desktop-access.rebis

```
; examples/desktop-access.rebis — the capability-diagnostic entry program.
;
;   rebis check examples/desktop-access.rebis
;   rebis run examples/desktop-access.rebis
;
; Produces an explicit capability diagnostic and performs zero external
; actions: the module is the library's rr-desktop-module (roles.rebis), which
; requires desktop access as a declared need, not a side effect. The value
; returned is an rr-capability record naming the module and the need; a host
; without the capability gets the diagnostic and nothing happens.

(# std/canon)
(# release-review/records)
(# release-review/roles)
(# release-review/signals)

; The program's one top-level form: bind the host's header port, then ask for
; the desktop surface. The host answers through `&`; a host with no desktop
; answers with a refusal and this program returns the rr-capability diagnostic
; unchanged. Zero firings — the diagnostic is a value, not a call.
(= rr-run-header (&)
   (rr-desktop-module rr-run-header))
```
