# Kaos

Kaos is the orchestration workspace. Contour is its shared design system.

## Product signature

Use **Kaos** at first contact, in the operating-system window, and in product
communication.

Tracked product assets live in `kaos-visual/assets/brand/`:

- `kaos-app-icon.svg` — operating-system icon
- `kaos.svg` — three interlocking squares for product pages and documentation

The icon is a copy of the source-controlled design library. Do not redraw it
inside Kaos.

## Interface principles

1. **Start with intent.** The empty workspace offers conversation, Rebis source,
   generation, and direct visual composition.
2. **Group by outcome.** Navigation is Create, Orchestrate, Observe, then
   configuration and layout controls.
3. **Reveal power progressively.** Keep the primary task and next action visible.
   Put model, reasoning, recovery, background work, and access controls behind a
   clearly named disclosure. `Ctrl K` still reaches every place, tab, layout,
   session action, and appearance setting.
4. **Expose state in words.** Ready, running, failed, and waiting states retain a
   written label beside their colour.
5. **Preserve earned colour.** Contour is the resting identity. Existing Kaos
   tint and chroma progress continues to grow from it. Danger never joins a tint.

## Semantic colour

The shipped palette is `kaos_core::theme::palette` in `kaos-core/src/theme.rs`.
Both modes are measured in the design library's `tokens/contrast.json` — that
file lives in the separate `busycapy` repository (`busycapy/design/tokens/contrast.json`),
not in this tree; Kaos copies those token values, it does not host the source.
The table below is that value set, not an aspiration: if a row and the code
disagree, the code is the identity.

| Role | Palette field | Light | Dark | Use |
| --- | --- | --- | --- | --- |
| Ground | `ground` | `#ffffff` | `#111111` | Main workspace |
| Surface | `chrome` | `#ffffff` | `#1a1a1a` | Chrome and panels |
| Surface alt | `fill` | `#f5f5f5` | `#242424` | Controls and selections |
| Text | `ink` | `#111111` | `#f5f5f5` | Primary content |
| Secondary text | `faint` | `#5e5e5e` | `#a3a3a3` | Supporting content |
| Heading and labels | `mid` | `#5e5e5e` | `#a3a3a3` | Pane titles and captions |
| Border | `rule` | `#ebebeb` | `#2e2e2e` | Passive structure |
| Action | `accent` | `#111111` | `#f5f5f5` | Primary action and active focus |
| Information | `secondary` | `#111111` | `#f5f5f5` | Flow and informational state |
| Success | `success` | `#1f7a4c` | `#6fcf97` | Free and completed state |
| Danger | `danger` | `#bc3333` | `#f08a80` | Failed and destructive state |

Two consequences are deliberate, not oversights:

- **Ground, Surface and Surface alt step apart, and the window draws that step.**
  `kaos-visual/src/theme.rs` copies `ground`, `chrome` and `fill` straight from
  `kaos_core::theme::palette` in its `surfaces` function, so the tints the
  palette stores are exactly what the window paints. The three names stay
  distinct on purpose — a call site that means "a control" should not have to
  say "the page" — but they are not held equal, and the test
  `surfaces_step_up_from_the_page` asserts the opposite: light mode is one
  white plane over a grey fill (`chrome == ground > fill`), and dark mode
  lightens upward (`ground < chrome < fill`).
- **Action, Information, Secondary text and Heading carry no hue of their own
  at rest.** `accent` and `secondary` are the ink; `mid` and `faint` are the
  same grey. There is no information or warning hue to show —
  `kaos-visual/src/theme.rs` resolves `State::Info` to `secondary` and
  `State::Warning` to `warning()`, which is the ink. Those roles exist for a
  tint, which may move `accent` and `secondary` while contrast correction keeps
  them legible, and for a written label. `danger` and `success` are the only hues at rest, and a
  tint never moves them.

Colour supports a label or symbol; it never replaces one. Keyboard focus is not
a separate hue — `focus()` is the ink, as `accent` is at rest — so focus is told
from activation by the label beside it.

## Type and geometry

- **Inter Tight Medium**: page and panel titles
- **IBM Plex Sans Regular/Medium**: controls, navigation, and prose
- **IBM Plex Mono Regular**: code, identifiers, shortcuts, and aligned values
- **EB Garamond Italic**: short endorsements only

The spacing rhythm is 4, 8, 12, 16, 24, and 32 px. Controls use 6 px corners;
panels use 12 px. Primary and frequent controls have at least a 30 px desktop
hit area. Structure comes from spacing and hairlines before another card is
introduced.

## Surface coverage

The shared palette in `kaos-core/src/theme.rs` drives terminal output and the
native application. `kaos-visual/src/theme.rs` installs the native component
skin, while `kaos-system/src/ui/theme.rs` keeps the embedded system studio in
the same family. The browser multiverse uses the same tokens and bundled fonts
in `kaos-visual/multiverse/`.

When adding a new view, use the semantic roles above, add it to the command
palette, give empty and failed states a recovery action, and test both themes
with keyboard-only navigation.

## Workspace shell

The native workspace follows the Contour shell: a header, persistent
navigation, task views, and a quiet status footer.

- **Header.** The *Kaos* wordmark sits over the sidebar so brand and
  navigation read as one column.
  The command bar takes the centre. Context — working directory and model —
  are pills on the right; the model pill opens a search over every model.
- **Tabs.** A selected tab is told apart by the accent rule under it and its
  stronger type, never by a raised block. A tab's close mark appears when it
  is selected or reached for.
- **Pages.** Chat, Settings, Runs and the Multiverse home read as pages: an
  Inter Tight title, a plain sentence about what the place is for, and its
  actions at the right — one filled primary, the rest outlined. Content keeps
  a reading measure (about 920 px) and centres in the tab; the Pleroma map is
  the exception and takes the room it is given.
- **States.** Ready and complete are moss, live work is the accent, waiting on
  a person is amber, stopped is danger, and an abstained run is information
  blue. The label always travels with the colour.
- **Empty places** open with a short editorial line and a sentence about what
  will be there.
- **Motif.** Home carries the one golden spiral, a hairline behind the
  introduction, running off the page.

Shared components live in `kaos-visual/src/kit.rs`; the extended Contour roles
(success, warning, focus, control border, on-accent, state washes) are methods
on `Ink` in `kaos-visual/src/theme.rs`.
