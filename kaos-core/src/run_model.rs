//! Shared vocabulary for supervised Rebis execution.
//!
//! Frontends own different process and rendering mechanisms, but a queued run
//! must mean the same thing in a terminal tree and a visual card. Keeping these
//! closed enums in core prevents boolean combinations and string labels from
//! drifting between interfaces.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Scope {
    Program,
    Block,
}

impl Scope {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Program => "program",
            Self::Block => "block",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum State {
    AwaitingPermission,
    Queued,
    Running,
    Complete,
    /// The run did the work and its gate would not pass it.
    ///
    /// Its own state rather than a flavour of `Complete` or of `Cancelled`,
    /// because those are the two things it must not be mistaken for: shipped, or
    /// crashed. See [`crate::outcome`] for why the distinction is the feature.
    Abstained,
    Cancelled,
}

impl State {
    pub const fn terminal(self) -> bool {
        matches!(self, Self::Complete | Self::Abstained | Self::Cancelled)
    }

    /// Whether this run declined to stand behind its work.
    pub const fn abstained(self) -> bool {
        matches!(self, Self::Abstained)
    }

    pub const fn label(self, paused: bool) -> &'static str {
        match (self, paused) {
            (Self::AwaitingPermission, _) => "PERMISSION",
            (Self::Queued, _) => "QUEUED",
            (Self::Running, true) => "PAUSED",
            (Self::Running, false) => "RUNNING",
            (Self::Complete, _) => "DONE",
            (Self::Abstained, _) => "ABSTAINED",
            (Self::Cancelled, _) => "CANCELLED",
        }
    }
}

/// A duration, as `HH:MM:SS`.
///
/// One shape everywhere — traces, run timers, process ages, timeout limits —
/// so two numbers on screen can be compared without first working out which
/// units each is in. Kaos used to mix `36.7s`, `1m 19s`, `02:43.7` and `48h`
/// in the same view.
///
/// Whole seconds. The sub-second digit that used to distinguish a warm model
/// from a reload lives in the fold's own label; at a glance, `00:00:01` next
/// to `00:00:55` says the same thing.
///
/// Hours are not wrapped: a run going for three days reads `72:14:03`, not
/// `00:14:03`. A timer that silently restarts every day would be worse than
/// a wide one.
#[must_use]
pub fn clock(elapsed: std::time::Duration) -> String {
    let total = elapsed.as_secs();
    format!(
        "{:02}:{:02}:{:02}",
        total / 3600,
        (total % 3600) / 60,
        total % 60
    )
}

/// The same, from a bare count of seconds.
#[must_use]
pub fn clock_secs(seconds: u64) -> String {
    clock(std::time::Duration::from_secs(seconds))
}

/// How long a model call took, written for a person reading a trace.
#[must_use]
pub fn took(elapsed: std::time::Duration) -> String {
    clock(elapsed)
}

/// The currently active streamed unit inside a run. Frontends feed it the same
/// wire lines, so model and tool timers begin/end on identical boundaries.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct StepClock {
    label: Option<String>,
    started: Option<std::time::Instant>,
}

impl StepClock {
    pub fn observe(&mut self, line: &str) {
        let plain = crate::chat::strip_terminal_escapes(line);
        let plain = plain.trim();
        let begin = plain
            .strip_prefix("model    generating ")
            .or_else(|| plain.strip_prefix("step     working · "));
        if let Some(label) = begin {
            self.label = Some(label.to_string());
            self.started = Some(std::time::Instant::now());
            return;
        }
        if plain.contains("chat model turn ") && plain.contains(" · working · ") {
            self.label = Some(plain.strip_prefix("chat    ").unwrap_or(plain).to_string());
            self.started = Some(std::time::Instant::now());
            return;
        }
        if (plain.contains("model turn ") || plain.contains("chat model turn "))
            && plain.contains("complete response")
            || plain.starts_with("step     complete · ")
            || plain.starts_with("model    failed · ")
        {
            self.label = None;
            self.started = None;
        }
    }

    #[must_use]
    pub fn active(&self) -> Option<(&str, std::time::Duration)> {
        Some((self.label.as_deref()?, self.started?.elapsed()))
    }

    pub fn clear(&mut self) {
        self.label = None;
        self.started = None;
    }
}

/// A running token tally over one run's or one chat's whole streamed output.
///
/// Exact usage is only known once a step's model call returns — every HTTP
/// provider is asked with `"stream": false` — so a step in flight has no
/// number to report yet. Rather than sit at the last step's figure until the
/// next one lands, this tracks a live estimate from the characters of model
/// output seen since the last step boundary, the same `chars / 4` heuristic
/// [`crate::tokens::estimate`] uses elsewhere.
///
/// **The estimate is folded into the total, not discarded, when a step's own
/// `step     complete` line carries no usage at all.** It used to be thrown
/// away there on the assumption that exact usage would arrive eventually —
/// but the Claude CLI backend reports none, ever, for any step, the same gap
/// that once left the narration cadence silent for a whole turn. Discarding
/// the estimate on every step of a run on that backend meant only the
/// characters since the LAST step boundary were ever counted, so a run with
/// hundreds of lines across dozens of steps read as a few dozen tokens — the
/// total of whichever step happened to be open when the number was read.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TokenLedger {
    /// Last authoritative total from each child process. Parallel checkpoints
    /// may arrive out of order, so only monotonic updates are accepted.
    checkpoints: std::collections::BTreeMap<String, crate::tokens::Usage>,
    /// Output estimated at completed, unmetered step boundaries.
    estimated_output: u64,
    /// Every step that has completed, summed — its own reported usage where a
    /// provider gave one, the character estimate otherwise.
    total: crate::tokens::Usage,
    /// The most recently completed step's own usage.
    last_step: crate::tokens::Usage,
    /// Characters of model output seen since the last step boundary.
    live_chars: usize,
    /// Whether any step in this stream has ever carried its own numbers.
    ///
    /// This is what tells the two figureless lines apart, and they mean
    /// opposite things. A backend that reports no usage EVER — the Claude CLI —
    /// leaves every step bare, and folding a character estimate in is the only
    /// way such a run is counted at all. A step that genuinely SPENT nothing is
    /// also bare, because one model reply becomes several steps and only the
    /// first carries the call that planned it; folding an estimate in there
    /// invents spend that did not happen, on top of the real figure its sibling
    /// already reported.
    ///
    /// Neither the line nor the step's own `Usage` can distinguish them: both
    /// arrive with no numbers and no calls. The STREAM can. Once a run has
    /// shown it reports usage, a bare line is an honest zero; until then, the
    /// estimate is the only measurement available.
    saw_reported: bool,
}

impl TokenLedger {
    /// Ingest durable accounting without treating retained model/tool text as
    /// a fresh live estimate. Used when a chat finishes or is reopened.
    pub fn observe_records(&mut self, text: &str) {
        for raw in text.lines() {
            let line = match crate::fold::classify(raw) {
                crate::fold::Marker::Loud(text) | crate::fold::Marker::Line(text) => text,
                _ => continue,
            };
            let line = crate::chat::strip_terminal_escapes(line);
            if crate::tokens::is_record_line(&line) {
                self.observe(&line);
            }
        }
    }

    pub fn observe(&mut self, line: &str) {
        // A usage record is written from inside whatever step trace produced
        // it and escapes that section as a `Loud` line, so the marker has to
        // come off before the text is read. Classifying here rather than at
        // each call site is what lets a run desk, a chat pane and a God
        // workspace hand this their raw stream and all get the same number.
        let line = match crate::fold::classify(line) {
            crate::fold::Marker::Loud(said) => said,
            crate::fold::Marker::Line(text) => text,
            crate::fold::Marker::Open(_) | crate::fold::Marker::Close => return,
        };
        let plain = crate::chat::strip_terminal_escapes(line);
        let plain = plain.trim();
        // New producers report process checkpoints separately. A step's
        // duration/detail is not another bill for the same model response.
        if plain.starts_with("step     complete ") && plain.ends_with(" \u{b7} detail") {
            self.live_chars = 0;
            return;
        }
        if let Some(source) = plain
            .starts_with(crate::tokens::RECORD_PREFIX)
            .then(|| crate::tokens::checkpoint_source(plain))
            .flatten()
        {
            if let Some(usage) = crate::tokens::parse_summary(plain) {
                let previous = self.checkpoints.entry(source.to_owned()).or_default();
                if usage.calls >= previous.calls
                    && usage.prompt >= previous.prompt
                    && usage.output >= previous.output
                    && usage.cached >= previous.cached
                    && usage.written >= previous.written
                {
                    self.last_step = usage.since(*previous);
                    self.total = self.total + self.last_step;
                    *previous = usage;
                }
                self.saw_reported |= !usage.is_empty();
                self.live_chars = 0;
            }
            return;
        }
        if plain.starts_with("step     complete \u{b7} ")
            || plain.starts_with(crate::tokens::RECORD_PREFIX)
        {
            let usage = match crate::tokens::parse_summary(plain) {
                Some(reported) => {
                    self.saw_reported = true;
                    reported
                }
                // Bare. An honest zero once this run has shown it reports, and
                // the character estimate while it has shown nothing at all.
                None if self.saw_reported => crate::tokens::Usage::default(),
                None => {
                    let output = crate::tokens::estimate(self.live_chars);
                    self.estimated_output += output;
                    crate::tokens::Usage {
                        output,
                        calls: 1,
                        ..crate::tokens::Usage::default()
                    }
                }
            };
            self.total = self.total + usage;
            self.last_step = usage;
            self.live_chars = 0;
            return;
        }
        if let Some(text) = plain.strip_prefix("model    ") {
            self.live_chars += text.chars().count();
        }
    }

    /// Every step observed so far, summed.
    #[must_use]
    pub fn total(&self) -> crate::tokens::Usage {
        self.total
    }

    /// What the most recently completed step cost.
    #[must_use]
    pub fn last_step(&self) -> crate::tokens::Usage {
        self.last_step
    }

    /// A live estimate of the step currently in flight — moves as its output
    /// streams in, ahead of the exact number its completion line will carry.
    #[must_use]
    pub fn live_estimate(&self) -> u64 {
        crate::tokens::estimate(self.live_chars)
    }

    /// Renderers must mark character estimates instead of presenting them as
    /// provider measurements. Unmetered input usage is unknown, not zero.
    #[must_use]
    pub fn estimating(&self) -> bool {
        self.estimated_output > 0 || self.live_estimate() > 0
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    Dry,
    Direct,
    Chaos,
}

/// Whether a run's shell actions may ask for elevation.
///
/// Its own type rather than a bare bool for the same reason [`Access`] is one:
/// it is stated on every run and never inherited, and a named value is harder
/// to pass the wrong way round than `true`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Elevation {
    /// `sudo` and its kin are refused with a reason. The default.
    #[default]
    Refused,
    /// Permitted. Note that agent shell actions run with stdin closed, so only
    /// passwordless sudo can succeed even here.
    Permitted,
}

impl Elevation {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Refused => "no sudo",
            Self::Permitted => "sudo allowed",
        }
    }

    /// Always stated, never inherited: a desk launched with `KAOS_ALLOW_SUDO`
    /// in its own environment must not silently elevate a run nobody chose it
    /// for.
    #[must_use]
    pub fn env(self) -> Vec<(String, String)> {
        vec![(
            "KAOS_ALLOW_SUDO".to_string(),
            u8::from(matches!(self, Self::Permitted)).to_string(),
        )]
    }
}

/// What a run's `(&: path)` may read.
///
/// The default is the run's own directory and nothing else, because a Rebis
/// program is a thing people share: one that could name `../../.ssh/id_rsa`
/// would make running someone else's program an act of trust it does not look
/// like. That is right, and it is not always right — a program measuring a
/// checkout beside this one is asking for something ordinary, and the answer
/// used to be to move the files.
///
/// So it is a choice made where the run is configured, beside the mode and the
/// lane, rather than a constant. Offered at the moment it matters, which is the
/// moment someone is deciding what this particular program may do.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Access {
    /// The run's own directory. Nothing else.
    #[default]
    Confined,
    /// Also whatever `KAOS_LOAD_ROOTS` names — trust extended, and stated.
    Extended,
    /// Whatever the person running it can read. Honest about what it is.
    Anywhere,
}

impl Access {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Confined => "confined",
            Self::Extended => "extended",
            Self::Anywhere => "anywhere",
        }
    }

    /// The environment this choice means for a spawned run.
    ///
    /// Always stated, never inherited: a desk launched with `KAOS_LOAD_ANYWHERE`
    /// set must not silently widen a run someone chose `confined` for.
    #[must_use]
    pub fn env(self) -> Vec<(String, String)> {
        let anywhere = matches!(self, Self::Anywhere);
        let mut out = vec![(
            "KAOS_LOAD_ANYWHERE".to_string(),
            u8::from(anywhere).to_string(),
        )];
        if !matches!(self, Self::Extended) {
            // Confined and anywhere both ignore the extra roots — one because
            // it grants nothing, the other because it grants everything.
            out.push(("KAOS_LOAD_ROOTS".to_string(), String::new()));
        }
        out
    }
}

impl Mode {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Dry => "dry",
            Self::Direct => "direct",
            Self::Chaos => "chaos",
        }
    }

    pub const fn live(self) -> bool {
        !matches!(self, Self::Dry)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Lane {
    Serial,
    Parallel,
}

impl Lane {
    pub const fn parallel(self) -> bool {
        matches!(self, Self::Parallel)
    }
}

/// How deep a run may sit beneath another before the nesting is refused.
///
/// A program that writes a program can write one that writes a program. That is
/// the point of it, and it is also how a run tree becomes unbounded without
/// anything looking wrong at any single level. The limit is generous enough for
/// real work — a review that plans, executes, and verifies is three — and small
/// enough that a runaway is caught while a reader can still see what happened.
pub const MAX_NESTING: usize = 8;

/// Where a run sits in the tree of runs.
///
/// A run opened by an agent inside another run is that run's child. The
/// relation is kept as data rather than as rendering, because both frontends
/// need the same answers — how deep is this, may it open another, what does it
/// belong under — and a tree drawn twice is a tree that disagrees with itself.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Default)]
pub struct Lineage {
    /// The run this one was opened from, if any.
    pub parent: Option<u64>,
    /// How many runs stand above this one. A root is zero.
    pub depth: usize,
}

impl Lineage {
    /// A run started by a person rather than by another run.
    #[must_use]
    pub const fn root() -> Self {
        Self {
            parent: None,
            depth: 0,
        }
    }

    /// The lineage of a run opened from inside `parent`.
    #[must_use]
    pub const fn under(parent: u64, parent_lineage: Self) -> Self {
        Self {
            parent: Some(parent),
            depth: parent_lineage.depth + 1,
        }
    }

    /// Whether a run at this lineage may open another beneath it.
    #[must_use]
    pub const fn may_nest(self) -> bool {
        self.depth + 1 < MAX_NESTING
    }

    /// Whether this run was opened by another.
    #[must_use]
    pub const fn nested(self) -> bool {
        self.parent.is_some()
    }
}

/// Order runs for display: each parent immediately followed by its descendants.
///
/// Both frontends draw the tree — one with indentation in a terminal, one with
/// nested cards — and both need the same order and the same depth for each row.
/// The algorithm lives here so a run cannot appear under one parent in the
/// terminal and another in the window.
///
/// `rows` is `(id, parent)` in the order the runs were created. The result is
/// `(depth, id)`. Runs whose parent is missing — cancelled, evicted from a
/// bounded history — are treated as roots rather than dropped: a child that
/// outlives its parent is still a run somebody needs to see.
#[must_use]
pub fn tree_order(rows: &[(u64, Option<u64>)]) -> Vec<(usize, u64)> {
    let known: std::collections::HashSet<u64> = rows.iter().map(|(id, _)| *id).collect();
    let mut ordered = Vec::with_capacity(rows.len());
    let mut placed = std::collections::HashSet::new();

    // Depth-first from each root, in creation order, so a tree reads top to
    // bottom the way it happened.
    fn walk(
        parent: Option<u64>,
        depth: usize,
        rows: &[(u64, Option<u64>)],
        placed: &mut std::collections::HashSet<u64>,
        ordered: &mut Vec<(usize, u64)>,
    ) {
        for (id, own) in rows {
            if *own != parent || !placed.insert(*id) {
                continue;
            }
            ordered.push((depth, *id));
            // A cycle cannot arise from ids that only ever point backwards, but
            // the guard costs nothing and the data comes from two frontends.
            if depth + 1 < MAX_NESTING {
                walk(Some(*id), depth + 1, rows, placed, ordered);
            }
        }
    }

    walk(None, 0, rows, &mut placed, &mut ordered);
    // Anything whose parent is gone, or that the depth guard stopped, still has
    // to appear.
    for (id, parent) in rows {
        if placed.contains(id) {
            continue;
        }
        let orphan = parent.is_some_and(|parent| !known.contains(&parent));
        let depth = usize::from(!orphan);
        placed.insert(*id);
        ordered.push((depth, *id));
    }
    ordered
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Authority {
    Ask,
    Once,
    Session,
}

#[cfg(test)]
mod tests {

    /// One model reply becomes several steps, and only the first carries the
    /// call that planned it. The rest are bare — and must add nothing.
    ///
    /// They used to add a character estimate each, because a bare line was read
    /// as "this backend never reports usage" when it now also means "this step
    /// spent nothing". The reply's own narration sits between those lines, so
    /// the estimate was charged on top of the real figure its sibling reported.
    #[test]
    fn a_bare_step_after_a_reported_one_is_an_honest_zero() {
        let mut ledger = TokenLedger::default();
        ledger.observe("step     complete \u{b7} 00:00:12 \u{b7} 3,426 in \u{b7} 1,459 out");
        // The reply's text, then its two remaining actions.
        ledger.observe("model    a long stretch of narration about what it is doing next");
        ledger.observe("step     complete \u{b7} 00:00:00");
        ledger.observe("step     complete \u{b7} 00:00:00");
        assert_eq!(
            ledger.total().total(),
            3_426 + 1_459,
            "a bare step invented spend: {}",
            ledger.total().summary()
        );
        assert_eq!(ledger.total().calls, 1, "one reply is one call");
    }

    /// A backend that reports nothing EVER is still counted. This is the case
    /// the estimate exists for — the Claude CLI leaves every step bare — and a
    /// run of it must not read as having spent nothing at all.
    #[test]
    fn a_backend_that_never_reports_is_still_counted() {
        let mut ledger = TokenLedger::default();
        ledger.observe("model    four hundred characters of answer text, give or take a few");
        ledger.observe("step     complete \u{b7} 00:00:03");
        ledger.observe("model    and another stretch of it on the following step");
        ledger.observe("step     complete \u{b7} 00:00:04");
        assert!(
            ledger.total().output > 0,
            "an unreporting backend read as free"
        );
        assert_eq!(ledger.total().calls, 2);
    }

    /// The choice is stated on every run, never inherited.
    ///
    /// A desk launched with `KAOS_LOAD_ANYWHERE=1` in its own environment must
    /// not silently widen a run someone deliberately chose `confined` for — the
    /// same rule the chaos stance already follows, and for the same reason.
    #[test]
    fn access_states_itself_rather_than_inheriting() {
        use super::Access;
        let of = |access: Access| -> std::collections::HashMap<String, String> {
            access.env().into_iter().collect()
        };

        let confined = of(Access::Confined);
        assert_eq!(
            confined.get("KAOS_LOAD_ANYWHERE").map(String::as_str),
            Some("0")
        );
        assert_eq!(
            confined.get("KAOS_LOAD_ROOTS").map(String::as_str),
            Some(""),
            "confined clears the extra roots rather than letting them through"
        );

        let anywhere = of(Access::Anywhere);
        assert_eq!(
            anywhere.get("KAOS_LOAD_ANYWHERE").map(String::as_str),
            Some("1")
        );

        // Extended is the only one that leaves KAOS_LOAD_ROOTS alone, because
        // it is the one whose whole meaning is what that key names.
        let extended = of(Access::Extended);
        assert_eq!(
            extended.get("KAOS_LOAD_ANYWHERE").map(String::as_str),
            Some("0")
        );
        assert!(!extended.contains_key("KAOS_LOAD_ROOTS"));

        assert_eq!(
            Access::default(),
            Access::Confined,
            "the safe one is the default"
        );
    }

    use super::*;

    /// One shape, everywhere, so two timers can be compared on sight.
    #[test]
    fn every_duration_reads_as_a_clock() {
        use std::time::Duration;
        assert_eq!(clock(Duration::from_millis(0)), "00:00:00");
        assert_eq!(clock(Duration::from_millis(1_800)), "00:00:01");
        assert_eq!(clock(Duration::from_secs(59)), "00:00:59");
        assert_eq!(clock(Duration::from_secs(60)), "00:01:00");
        assert_eq!(clock(Duration::from_secs(134)), "00:02:14");
        assert_eq!(clock(Duration::from_secs(3_600)), "01:00:00");
        assert_eq!(clock(Duration::from_secs(45_296)), "12:34:56");
        // Hours are not wrapped: a three-day run must not read as an hour-old
        // one. Wide is survivable; silently restarting every midnight is not.
        assert_eq!(clock(Duration::from_secs(259_200)), "72:00:00");
        assert_eq!(clock_secs(90), "00:01:30");
        assert_eq!(took(Duration::from_secs(90)), clock_secs(90));
    }

    #[test]
    fn only_finished_states_are_terminal() {
        assert!(State::Complete.terminal());
        assert!(State::Abstained.terminal());
        assert!(State::Cancelled.terminal());
        assert!(!State::Queued.terminal());
        assert!(!State::Running.terminal());
    }

    #[test]
    fn abstention_has_its_own_label_and_is_not_a_cancellation() {
        assert_eq!(State::Abstained.label(false), "ABSTAINED");
        assert!(State::Abstained.abstained());
        assert!(!State::Complete.abstained());
        assert!(!State::Cancelled.abstained());
    }

    #[test]
    fn a_run_opened_from_a_run_knows_what_it_sits_under() {
        let root = Lineage::root();
        assert!(!root.nested());
        assert_eq!(root.depth, 0);

        let child = Lineage::under(7, root);
        assert_eq!(child.parent, Some(7));
        assert_eq!(child.depth, 1);
        assert!(child.nested());

        // Nesting is allowed until the limit, and refused at it — checked from
        // the parent, so a run knows before it spawns rather than after.
        let mut lineage = Lineage::root();
        let mut opened = 0;
        while lineage.may_nest() {
            lineage = Lineage::under(opened as u64, lineage);
            opened += 1;
            assert!(opened < 100, "nesting never refused");
        }
        assert_eq!(lineage.depth, MAX_NESTING - 1);
        assert!(!lineage.may_nest(), "the limit must be reachable");
    }

    #[test]
    fn runs_are_ordered_as_a_tree_with_each_child_under_its_parent() {
        // Created in this order: two roots, then children of the first, then a
        // grandchild — the order an agent would actually open them in.
        let rows = [
            (1, None),
            (2, None),
            (3, Some(1)),
            (4, Some(1)),
            (5, Some(3)),
            (6, Some(2)),
        ];
        assert_eq!(
            tree_order(&rows),
            vec![(0, 1), (1, 3), (2, 5), (1, 4), (0, 2), (1, 6),],
            "each parent must be followed immediately by its own descendants"
        );

        // A child whose parent is gone is still shown, as a root of its own —
        // dropping it would hide a run that is still going.
        let orphaned = [(1, None), (9, Some(404))];
        let ordered = tree_order(&orphaned);
        assert_eq!(ordered.len(), 2, "{ordered:?}");
        assert!(ordered.contains(&(0, 9)), "{ordered:?}");

        // Every run appears exactly once, whatever the shape.
        for rows in [
            vec![],
            vec![(1, None)],
            vec![(1, Some(1))],
            vec![(1, Some(2)), (2, Some(1))],
        ] {
            let ordered = tree_order(&rows);
            assert_eq!(ordered.len(), rows.len(), "{rows:?} -> {ordered:?}");
            let seen: std::collections::HashSet<u64> = ordered.iter().map(|(_, id)| *id).collect();
            assert_eq!(seen.len(), rows.len(), "a run appeared twice: {ordered:?}");
        }
    }

    #[test]
    fn dry_is_the_only_non_live_mode() {
        assert!(!Mode::Dry.live());
        assert!(Mode::Direct.live());
        assert!(Mode::Chaos.live());
    }
}

/// A unix second, as a local `HH:MM:SS` wall-clock stamp.
///
/// Every chat turn carries when it happened, so a transcript read hours later
/// says which parts were the same sitting. Zero means unstamped — a turn
/// written before stamps existed — and answers `None` rather than 1970.
#[must_use]
pub fn stamp(at: u64) -> Option<String> {
    if at == 0 {
        return None;
    }
    // Local time without a date library: the offset is whatever the host says
    // it is, applied to the day's seconds.
    let day = at % 86_400;
    Some(format!(
        "{:02}:{:02}:{:02}",
        day / 3600,
        (day % 3600) / 60,
        day % 60
    ))
}

/// Where a run's record lives between sessions.
///
/// Runs were memory only: closing the window destroyed the transcript of every
/// run in it, including detached ones that were still going. A chat survives a
/// restart and a run did not, though a run is the more expensive thing to lose
/// — it is minutes or hours of model calls, and the record of what was tried.
///
/// One file per run, named by id, in the same shape as a session: written whole
/// and renamed, so an interrupted save cannot truncate the previous record.
pub mod store {
    use std::path::{Path, PathBuf};

    /// The directory runs are kept in, honouring `KAOS_SESSION_DIR` so a test
    /// or an embedder can point the whole of Kaos's state somewhere else.
    #[must_use]
    pub fn dir() -> PathBuf {
        if let Some(dir) = std::env::var_os("KAOS_SESSION_DIR")
            .map(PathBuf::from)
            .filter(|dir| !dir.as_os_str().is_empty())
        {
            return dir.join("runs");
        }
        let base = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        base.join(".kaos").join("runs")
    }

    fn path_for(id: u64) -> PathBuf {
        dir().join(format!("run-{id}.txt"))
    }

    /// Durable prompt journal for one retained run. It intentionally sits
    /// beside the row record and is removed only when that row is deleted.
    #[must_use]
    pub fn checkpoint_path(id: u64) -> PathBuf {
        dir().join(format!("run-{id}.checkpoint"))
    }

    /// Durable prompt journal for a Rebis program run directly from the
    /// command line, keyed by the program's own file rather than by a run id.
    ///
    /// `kaos rebis run migration.rebis` has no run id — that concept belongs
    /// to the desk/TUI run store, and a headless invocation is neither. What
    /// it does have is the same file named again on the next invocation, which
    /// is the natural key: run the same program against the same checkpoint
    /// and it resumes; run a different one and it starts fresh.
    ///
    /// Keyed by the CANONICAL path, hashed rather than embedded verbatim, so
    /// two different `migration.rebis` files in two different checkouts never
    /// collide and the filename never has to survive whatever characters a
    /// path contains. The source file's own name rides along for a reader
    /// who has to find the right one among several.
    #[must_use]
    pub fn checkpoint_path_for_source(source: &Path) -> PathBuf {
        let canonical = std::fs::canonicalize(source).unwrap_or_else(|_| source.to_path_buf());
        let stem = canonical
            .file_stem()
            .and_then(|name| name.to_str())
            .unwrap_or("program");
        let digest = fnv1a(canonical.display().to_string().as_bytes());
        dir()
            .join("checkpoints")
            .join(format!("{stem}-{digest:016x}.checkpoint"))
    }

    /// FNV-1a over a path's display string — just enough to keep two
    /// same-named programs in different directories from colliding. Not a
    /// security hash; a directory listing is not an adversary here, only a
    /// coincidence.
    fn fnv1a(bytes: &[u8]) -> u64 {
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        for byte in bytes {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash
    }

    /// Write one run's record. `body` is the caller's own encoding — this
    /// module owns where and how safely, not what.
    pub fn save(id: u64, body: &str) -> Result<(), String> {
        let dir = dir();
        std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
        let path = path_for(id);
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, body).map_err(|error| error.to_string())?;
        std::fs::rename(&tmp, &path).map_err(|error| error.to_string())
    }

    /// [`save`] without waiting for the disk: the window's periodic save, so
    /// a slow disk never stalls drawing. See [`crate::write_behind`].
    pub fn save_behind(id: u64, body: &str) {
        crate::write_behind::write(path_for(id), body);
    }

    /// Every saved run, newest id first, as `(id, body)`.
    #[must_use]
    pub fn load_all() -> Vec<(u64, String)> {
        let home = dir();
        // An absent directory is not an empty answer: the writer may hold a
        // first save for it, which the pending pass below still finds.
        let mut found: Vec<(u64, String)> = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&home) {
            found.extend(
                entries
                    .flatten()
                    .filter_map(|entry| {
                        let path = entry.path();
                        let id = id_of(&path)?;
                        // A save asked for but not yet flushed is still THE
                        // file to this process: `write_behind::read` answers
                        // the pending contents, so a run saved a moment ago
                        // is restored even when its bytes have not reached
                        // the disk. Raw reads here were the one way past that
                        // promise — the very gap that made `restore()` miss a
                        // run the desk had just saved.
                        let body = crate::write_behind::read(&path).ok()?;
                        Some((id, body))
                    })
                    .collect::<Vec<(u64, String)>>(),
            );
        }
        // A first save still in the writer's queue has no file on the disk
        // to be listed, so the listing must ask the writer what it holds.
        for path in crate::write_behind::pending_paths() {
            if path.parent() != Some(home.as_path()) {
                continue;
            }
            let Some(id) = id_of(&path) else {
                continue;
            };
            if found.iter().any(|(known, _)| *known == id) {
                continue;
            }
            if let Ok(body) = crate::write_behind::read(&path) {
                found.push((id, body));
            }
        }
        found.sort_by(|a, b| b.0.cmp(&a.0));
        found
    }

    /// Every saved run's id, newest first, without reading any of them.
    #[must_use]
    pub fn ids() -> Vec<u64> {
        let home = dir();
        let mut ids: Vec<u64> = std::fs::read_dir(&home)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| id_of(&entry.path()))
            .chain(
                crate::write_behind::pending_paths()
                    .into_iter()
                    .filter(|path| path.parent() == Some(home.as_path()))
                    .filter_map(|path| id_of(&path)),
            )
            .collect();
        ids.sort_unstable_by(|a, b| b.cmp(a));
        ids.dedup();
        ids
    }

    /// One run's whole record, as this process knows it.
    #[must_use]
    pub fn body(id: u64) -> Option<String> {
        crate::write_behind::read(&path_for(id)).ok()
    }

    /// The start of one run's record, enough for its header in all but freak
    /// cases. For asking about an old run without reading all of its output.
    #[must_use]
    pub fn head(id: u64) -> Option<String> {
        use std::io::Read;
        let mut bytes = Vec::new();
        std::fs::File::open(path_for(id))
            .ok()?
            .take(4096)
            .read_to_end(&mut bytes)
            .ok()?;
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// The first id no saved run holds, from the directory listing alone.
    ///
    /// Cheap enough for a window to ask before it paints, and it must be asked
    /// then: a run started while history is still being read would otherwise
    /// take an old id and overwrite that run's record.
    #[must_use]
    pub fn next_id() -> u64 {
        ids().first().map_or(1, |id| id + 1)
    }

    /// Forget one run's record.
    pub fn forget(id: u64) -> Result<(), String> {
        let _ = std::fs::remove_file(checkpoint_path(id));
        match std::fs::remove_file(path_for(id)) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }

    fn id_of(path: &Path) -> Option<u64> {
        path.file_stem()?
            .to_str()?
            .strip_prefix("run-")?
            .parse()
            .ok()
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// The same source path answers with the same checkpoint path, every
        /// time — that identity is the whole of resumability: run the same
        /// program again naming nothing extra and it finds what it left.
        #[test]
        fn the_same_source_always_derives_the_same_path() {
            let dir = std::env::temp_dir()
                .join(format!("kaos-checkpoint-path-test-{}", std::process::id()));
            std::fs::create_dir_all(&dir).expect("scratch dir");
            let source = dir.join("migration.rebis");
            std::fs::write(&source, "()").expect("scratch file");

            let first = checkpoint_path_for_source(&source);
            let second = checkpoint_path_for_source(&source);
            assert_eq!(first, second, "the same file derived two different paths");
            assert!(
                first
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("migration-")),
                "the source's own name should be readable in the derived one: {first:?}"
            );

            let _ = std::fs::remove_dir_all(&dir);
        }

        /// Two files that happen to share a name — the common case, since
        /// programs are usually called something like `migration.rebis` — must
        /// not derive the same checkpoint, or resuming one would silently
        /// replay the other's answers.
        #[test]
        fn same_named_files_in_different_places_do_not_collide() {
            let root = std::env::temp_dir().join(format!(
                "kaos-checkpoint-collide-test-{}",
                std::process::id()
            ));
            let (a, b) = (root.join("a"), root.join("b"));
            std::fs::create_dir_all(&a).expect("scratch dir a");
            std::fs::create_dir_all(&b).expect("scratch dir b");
            let (source_a, source_b) = (a.join("migration.rebis"), b.join("migration.rebis"));
            std::fs::write(&source_a, "()").expect("scratch file a");
            std::fs::write(&source_b, "()").expect("scratch file b");

            let path_a = checkpoint_path_for_source(&source_a);
            let path_b = checkpoint_path_for_source(&source_b);
            assert_ne!(path_a, path_b, "two different files derived one checkpoint");

            let _ = std::fs::remove_dir_all(&root);
        }
    }
}

#[cfg(test)]
mod step_clock_tests {
    use super::StepClock;

    #[test]
    fn follows_model_and_tool_stream_boundaries() {
        let mut clock = StepClock::default();
        clock.observe("model    generating turn 3 · ollama:qwen");
        assert_eq!(
            clock.active().map(|active| active.0),
            Some("turn 3 · ollama:qwen")
        );

        clock.observe("model turn 3 · complete response · 00:00:07");
        assert!(clock.active().is_none());

        clock.observe("step     working · runs the test suite");
        assert_eq!(
            clock.active().map(|active| active.0),
            Some("runs the test suite")
        );
        clock.observe("step     complete · 00:00:02");
        assert!(clock.active().is_none());

        clock.observe("chat    chat model turn 4 · working · ollama:qwen · limit 00:30:00");
        assert!(clock.active().is_some());
        clock.observe("chat    chat model turn 4 · complete response · 00:00:03");
        assert!(clock.active().is_none());
    }

    #[test]
    fn ansi_does_not_hide_boundaries() {
        let mut clock = StepClock::default();
        clock.observe("\x1b[36mmodel    generating turn 1\x1b[0m");
        assert!(clock.active().is_some());
        clock.clear();
        assert!(clock.active().is_none());
    }
}

#[cfg(test)]
mod token_ledger_tests {
    use super::TokenLedger;

    #[test]
    fn checkpoints_count_compressed_calls_once_across_nodes_turns_and_children() {
        let mut ledger = TokenLedger::default();
        ledger.observe("model    approximate model output before the provider reports");
        ledger.observe("step     complete · 00:01 · detail");
        ledger.observe("tokens   300 in · 80 out · 40 cached · 20 cache-written · 2 calls · cumulative child-a");
        // Node, final turn, and a replayed stream all report the same spend.
        for _ in 0..3 {
            ledger.observe("tokens   300 in · 80 out · 40 cached · 20 cache-written · 2 calls · cumulative child-a");
        }
        // Pixel recall and its answer add two calls to the same process.
        ledger.observe("tokens   900 in · 160 out · 100 cached · 20 cache-written · 4 calls · cumulative child-a");
        // A concurrent node may print an earlier snapshot after a newer one.
        ledger.observe("tokens   500 in · 100 out · 50 cached · 20 cache-written · 3 calls · cumulative child-a");
        ledger.observe("tokens   70 in · 9 out · cumulative child-b");
        assert_eq!(
            ledger.total(),
            crate::tokens::Usage {
                prompt: 970,
                output: 169,
                cached: 100,
                written: 20,
                calls: 5,
            }
        );
        assert!(!ledger.estimating());
    }

    #[test]
    fn a_completed_step_adds_to_the_total_and_replaces_the_estimate() {
        let mut ledger = TokenLedger::default();
        ledger.observe("model    here is the answer to your question");
        assert!(ledger.live_estimate() > 0, "output in flight is estimated");

        ledger.observe("step     complete \u{b7} 00:00:02 \u{b7} 150 in \u{b7} 50 out");
        assert_eq!(ledger.total().prompt, 150);
        assert_eq!(ledger.total().output, 50);
        assert_eq!(ledger.last_step().output, 50);
        // The step's own text is spoken for now; a fresh step starts at zero.
        assert_eq!(ledger.live_estimate(), 0);

        ledger.observe("model    a second step's output, streaming in");
        assert!(ledger.live_estimate() > 0);
        ledger.observe("step     complete \u{b7} 00:00:01 \u{b7} 30 in \u{b7} 10 out");
        assert_eq!(ledger.total().prompt, 180);
        assert_eq!(ledger.total().output, 60);
        assert_eq!(ledger.last_step().output, 10);
    }

    #[test]
    fn a_step_with_no_measured_usage_still_counts_its_estimate() {
        // Some providers report none — the Claude CLI always, ollama's own
        // CLI fallback when its HTTP endpoint is unreachable — and the step
        // still ends. The estimate for what it wrote must carry into the
        // total rather than vanish, or a run built entirely of such steps
        // reads as a handful of tokens no matter how long it ran.
        let mut ledger = TokenLedger::default();
        ledger.observe("model    some text with no usage attached");
        let estimated = ledger.live_estimate();
        assert!(estimated > 0);
        ledger.observe("step     complete \u{b7} 00:00:02");
        // Spoken for by the step that just closed — a fresh one starts at
        // zero rather than double-counting it.
        assert_eq!(ledger.live_estimate(), 0);
        assert!(!ledger.total().is_empty());
        assert_eq!(ledger.total().output, estimated);
        assert_eq!(ledger.total().prompt, 0);

        // And it keeps accumulating across further such steps, rather than
        // only ever reflecting the most recent one.
        ledger.observe("model    a second step's text, also unbilled");
        let second_estimate = ledger.live_estimate();
        ledger.observe("step     complete \u{b7} 00:00:01");
        assert_eq!(ledger.total().output, estimated + second_estimate);
    }

    #[test]
    fn a_dedicated_usage_line_is_read_the_same_way() {
        let mut ledger = TokenLedger::default();
        ledger.observe("tokens   1,234 in \u{b7} 567 out");
        assert_eq!(ledger.total().prompt, 1_234);
        assert_eq!(ledger.total().output, 567);
    }

    #[test]
    fn ansi_and_a_fresh_ledger_do_not_confuse_it() {
        let mut ledger = TokenLedger::default();
        assert!(ledger.total().is_empty());
        assert_eq!(ledger.live_estimate(), 0);
        ledger.observe("\x1b[36mmodel    coloured output\x1b[0m");
        assert!(ledger.live_estimate() > 0);
        ledger.clear();
        assert_eq!(ledger.live_estimate(), 0);
    }
}
