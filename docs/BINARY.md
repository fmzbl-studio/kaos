# Binary mode — a run whose shape you choose

Normally a program decides its own path. In binary mode the program is a tree of
**forks**, and a person opens one door at a time.

```lisp
(# kaos/binary)

(door "cautious" ("write it with every check")
      "fast"     ("write the smallest thing that works"))
```

Run that, and Kaos raises a fullscreen screen with two doors on it. `←` and `→`
move; enter or a click opens one. The branch behind the other door is never
expanded.

---

## Why this is worth a mode

`%` — Rebis's binary gate — is **lazy**. It runs its condition, then expands
exactly one continuation and never looks at the other. So a fork tree six deep
costs six steps, not sixty-four.

And when the condition is a hand on an arrow key, deciding costs **zero model
calls**. What gets paid for is the work behind the door that was opened.

That is Rebis's central claim — cost readable off the page before it is paid —
applied to exploration, which is otherwise the one shape that defeats it. The
game is not decoration on top: it is what makes a person willing to sit through
six decisions.

---

## The vocabulary

`kaos/binary` is embedded in Kaos and cannot be shadowed by a file, because a
composer is told to write against these macros and a program whose vocabulary
might not be installed is a program that might not parse.

| macro | what it is |
|---|---|
| `(door left-caption left right-caption right)` | one fork, answered by hand |
| `(fork-or caption work otherwise)` | one door and the way past it |
| `(both-ways caption-a a caption-b b)` | the same, inside `{}` so the route not taken leaves no evidence |

Every form is a gate and an obtain. Neither fires, so **the vocabulary costs
zero**.

### Captions are separate from the work

Four operands, not two, and this is forced rather than chosen. A caption is
interpolated into the fork's source string, and only written text interpolates —
a branch that is real work (`("write it")`) has no characters to contribute, so a
two-parameter door would arrive at the host with two blank signs.

Keep captions short. They are read at a glance, not studied.

---

## How it works underneath

Nothing was added to the language. A `door` is one `%` whose condition is one
`(&: …)`:

```lisp
(~ door (left-caption left right-caption right)
  '(% (&: ($ "door:" ,left-caption "␟" ,right-caption)) ,left ,right))
```

`(&)` would not do: it hands the host only the name an enclosing `=` is about to
bind, and a macro cannot parameterize that name. Macro hygiene does make those
names unique per expansion — enough to *route* a delivery — but a unique id is
not a caption, and a picker with no captions is not a choice.

`(&: source)` interpolates its operand exactly as a `$` operand does. That is the
channel.

The host recognises the `door:` scheme **before any path resolution**, so a fork
never reaches the filesystem and a path is never mistaken for a fork. The left
door is `%`'s `when-one` branch, so the source reads in the order the screen
draws.

---

## The screens

**Terminal** — the fork takes the whole screen. Not for drama: a lazy `%` means
the branch behind each door has not been expanded yet, so there is genuinely
nothing else to show, and a run browser underneath would only be offering the
past of a program asking about its future.

```
← →      choose
enter    or click opens it
tab      flip, to compare the two captions without deciding
esc      decide later — the run stays parked, f reopens
```

A click decides. The two targets are half a screen each and the screen only
exists while a program is waiting on this question.

**Visual** — the same thing as a **which way** section, opened and selected
automatically when a run stops at a fork. It holds no state: the question
belongs to the run, so a door opened in one window stops being a question in a
torn-off tab showing the same run.

---

## What the record says

The door not taken is named too:

```
door        → cautious · not fast
```

A lazy `%` never expands the other branch, so this line is the only evidence
that there was ever a choice there.

---

## Getting a program

`kaos_agent::composer::compose_binary_program` turns an intent into a fork tree
up front, with captions written for every level. A valid reply normally takes
one model draw; malformed Rebis source can trigger up to two corrective retries.

The tree is therefore **fixed before you play**: your choices select a path
through a tree that already exists, and the runtime cost of each path can be
read before starting. This does not include the separate composition draws used
to create the program. The alternative — regenerating each level as you descend,
using `><` — would react to your choices but costs a call per level and stops
being readable up front.

> The composer function exists and shares the chaos composer's validation path,
> but **nothing calls it yet**: there is no `/binary` command or stance. Programs
> are written by hand today. See `examples/binary.rebis`.

---

## Try it

**Binary mode needs an interactive host.** Open `examples/binary.rebis` in the
terminal editor or the visual editor and run it — those are the two surfaces
with a picker to answer the fork.

From a shell you can check that it parses and expands, but not run it:

```bash
kaos rebis run --dry "$(cat examples/binary.rebis)"
```

```text
event    module kaos/binary loaded · 3 definition(s)
event    macro door expanded · 255 remaining
diagnostic no input available for port `door:explain it␟change it`
diagnostic binary gate must return `0` or `1`, but returned no value
```

That is the correct outcome, and it shows the whole chain working: the module
loaded, the macro expanded, and the fork reached the host carrying both captions
— there is simply nobody there to open a door. A detached or piped run gets the
same result, so binary mode and `/background` do not combine.
