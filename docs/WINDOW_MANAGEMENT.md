# Window management

These controls apply to Kaos Visual document tabs and the dockable sections in
the Mandala, God, System, Sigils, Actions, and Processes views.

- Drag a divider to resize adjoining panels. Double-click it to balance the
  two sides. A focused divider also accepts the arrow keys.
- Drag a tab toward a panel's left, right, top, or bottom edge to split that
  space. Drop in the center to join its tabs, or over a tab to reorder them.
- Choose **Float tab** from the command palette to float the active tab inside
  the main window. You can also hold **Alt** (**Option** on macOS) while
  dragging a tab. Dragging a tab beyond the main window opens it in its own OS
  window.
- A document tab shows **×** next to its name wherever it has been moved: in
  a split's tab bar, a floating window's title, or its own OS window. Closing
  there asks the same confirmation as the main tab strip.
- Move a floating window by its title; resize it from any edge or corner.
  Drag its title back onto a docking location, or click **↙** to return it.
- During a move, the highlighted rectangle shows the resulting placement and
  size. Release to apply it, or press **Esc** to cancel.
- The document strip's **layout** menu groups tabs or arranges them in rows,
  columns, or a golden spiral. It also has a **Reset to default** command.

Removing or moving a panel collapses empty splits. The remaining panels fill
the freed space. Minimum sizes propagate through nested splits; when the app
window is too small to accommodate them, the panels share the available space
proportionally. A panel that opens as its own OS window is placed where it
was dropped, even outside the main window; a window drawn inside Kaos (when the
platform has no second window to give) stays within the current viewport.

Moving a panel retains its document identity, unsent drafts, selections,
editing history, scroll memory, and runtime owner. It does not start another
run or duplicate a workspace. Arrangements remain in memory for the current
app session. A section docks within its owning workspace; its floating windows
are shown while that workspace is visible.

The **Open tab in native window** command opens the active tab in its own OS
window. Closing that window returns the tab to the main window. Drag docking
applies to tabs and floating panels inside Kaos.
