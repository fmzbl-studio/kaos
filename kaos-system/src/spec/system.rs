//! What a system *is*.
//!
//! A [`System`] is the whole artifact: who it is, what it promises, what it
//! refuses to spend, and the executable Rebis that does the work. It is the
//! thing you save to a file, commit, hand to a registry, give to a builder
//! agent to revise, and send to Kaos to run — one representation for all
//! five, because a framework with an authoring model and a *separate*
//! deployment model is a framework where the two disagree in production.
//!
//! # The program is the source of truth
//!
//! A system holds either a [`Graph`] — the visual, editable authoring form —
//! or authored Rebis [`Program::Source`]. Either way,
//! [`System::canonical_source`] is what gets compiled, checked, priced,
//! fingerprinted and run. The contract and the manifest describe the
//! system; they never stand in for it. Authored source is preserved byte
//! for byte and never rewritten, because a framework that reformats your
//! program has taken it away from you.
//!
//! # Nothing here spends anything
//!
//! [`System::build`] compiles and prices without running. [`System::ready`]
//! additionally enforces the [`Profile`], and is the *only* door to
//! execution — see [`crate::run`]. Every refusal happens before a call
//! fires, which is what makes the price worth showing.

use super::edit::{Applied, Done, Edit, EditError};
use super::element::{Element, Policy};
use super::graph::Graph;
use super::Price;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt;

/// The version of this serialised system specification.
///
/// This version describes the framework envelope, not the Rebis language or
/// the system's own release version in [`Manifest::version`].
pub const SPEC_VERSION: u16 = 1;

/// Human and machine-facing identity for a reusable AI system.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// Stable identifier used by registries and automation.
    pub id: String,
    /// Display name for a person.
    pub name: String,
    /// What this system is for.
    #[serde(default)]
    pub description: String,
    /// The system author's release version, independent from the schema.
    #[serde(default = "default_manifest_version")]
    pub version: String,
    /// Searchable capabilities or domains.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Open-ended, string-only data for a registry or build pipeline.
    ///
    /// String values make this safe for AI-produced edits and easy to carry
    /// through JSON/YAML without losing an application's data model.
    #[serde(default)]
    pub metadata: BTreeMap<String, String>,
}

impl Default for Manifest {
    fn default() -> Self {
        Self {
            id: "untitled-system".into(),
            name: "Untitled system".into(),
            description: String::new(),
            version: default_manifest_version(),
            tags: Vec::new(),
            metadata: BTreeMap::new(),
        }
    }
}

impl Manifest {
    #[must_use]
    pub fn named(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            ..Self::default()
        }
    }
}

/// One named value crossing a system boundary.
///
/// Rebis remains responsible for executable type checking.  These fields are
/// the semantic contract an operator or builder agent uses when deciding how
/// to wire systems together.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Field {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_required")]
    pub required: bool,
}

impl Field {
    #[must_use]
    pub fn required(name: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            required: true,
        }
    }

    #[must_use]
    pub fn optional(name: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            required: false,
        }
    }
}

/// A result property the system should uphold.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Expectation {
    /// A short stable name, such as `grounded` or `json-output`.
    pub name: String,
    /// The observable condition to evaluate.
    pub description: String,
    /// Whether a failed expectation blocks a release.
    #[serde(default = "default_required")]
    pub required: bool,
}

impl Expectation {
    #[must_use]
    pub fn required(name: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            required: true,
        }
    }

    #[must_use]
    pub fn advisory(name: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            required: false,
        }
    }
}

/// The declared boundary of an AI system.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contract {
    #[serde(default)]
    pub inputs: Vec<Field>,
    #[serde(default)]
    pub outputs: Vec<Field>,
    #[serde(default)]
    pub expectations: Vec<Expectation>,
}

impl Contract {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.inputs.is_empty() && self.outputs.is_empty() && self.expectations.is_empty()
    }
}

/// Execution requirements checked before a system is sent to a host.
///
/// Provider, model, credentials, and tool authority belong to Kaos's harness;
/// this profile only carries guards that can be truthfully checked from Rebis
/// source.  That keeps it portable between the visual editor, a registry, and
/// an AI builder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    /// Refuse when Rebis proves that the program must fire more than this many
    /// model calls. `None` means there is no framework-level call ceiling.
    #[serde(default)]
    pub call_ceiling: Option<u32>,
    /// Refuse source with parse, type, or framework validation diagnostics.
    #[serde(default = "default_true")]
    pub require_clean_diagnostics: bool,
    /// Refuse graphs with a known feedback cycle.
    ///
    /// Rebis's cost is a lower bound, so this is intentionally called
    /// *known* boundedness: generated source may still have work the static
    /// analysis cannot count.
    #[serde(default)]
    pub require_known_bounded_cost: bool,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            call_ceiling: None,
            require_clean_diagnostics: true,
            require_known_bounded_cost: false,
        }
    }
}

impl Profile {
    /// The `0` convention expected by the existing local Kaos runner.
    #[must_use]
    pub fn local_call_ceiling(&self) -> u32 {
        self.call_ceiling.unwrap_or(0)
    }

    /// Check the parts of this profile that are observable from a compiled
    /// system. A successful result does not claim an upper bound on dynamic
    /// work; it only enforces the declared, provable guards.
    pub fn check(&self, compiled: &Built) -> Result<(), ProfileErrors> {
        let mut violations = Vec::new();
        if self.require_clean_diagnostics && !compiled.diagnostics.is_empty() {
            violations.push("the compiled system has diagnostics".to_string());
        }
        if self.require_known_bounded_cost && compiled.price.unbounded {
            violations.push("the graph contains a feedback cycle with no known upper bound".into());
        }
        if let Some(ceiling) = self.call_ceiling {
            if compiled.price.fires > ceiling {
                // The message carries the argument and not only the numbers.
                // A person who does not know that a floor cannot over-count
                // has no reason to trust a refusal, and will raise the
                // ceiling reflexively — which is the one outcome this guard
                // exists to prevent.
                violations.push(format!(
                    "the proven floor is {} calls and the ceiling is {ceiling}. This is a \
                     floor, not an estimate — the system really does spend at least that.",
                    compiled.price.fires
                ));
            }
        }
        if violations.is_empty() {
            Ok(())
        } else {
            Err(ProfileErrors { violations })
        }
    }
}

/// The executable representation held by a system specification.
///
/// [`Program::Graph`] is editable through [`Edit`].
/// [`Program::Source`] is for hand-authored or imported Rebis and is
/// deliberately not rewritten by this framework.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Program {
    Graph(Graph),
    Source(String),
}

/// A versioned, serialisable AI-system definition.
///
/// This is the artifact an AI builder should create and revise.  It carries
/// the human contract alongside executable Rebis, but never substitutes the
/// contract for source: call [`Self::build`] before a run and use the
/// resulting [`Built::source`] as the program sent to Kaos.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct System {
    #[serde(default = "current_spec_version")]
    pub schema_version: u16,
    #[serde(default)]
    pub manifest: Manifest,
    #[serde(default)]
    pub contract: Contract,
    #[serde(default)]
    pub profile: Profile,
    pub program: Program,
}

impl Default for System {
    fn default() -> Self {
        Self::from_graph(Graph::new())
    }
}

impl System {
    #[must_use]
    pub fn new(manifest: Manifest, contract: Contract, profile: Profile, program: Program) -> Self {
        Self {
            schema_version: SPEC_VERSION,
            manifest,
            contract,
            profile,
            program,
        }
    }

    #[must_use]
    pub fn from_graph(graph: Graph) -> Self {
        Self::new(
            Manifest::default(),
            Contract::default(),
            Profile::default(),
            Program::Graph(graph),
        )
    }

    #[must_use]
    pub fn from_source(source: impl Into<String>) -> Self {
        Self::new(
            Manifest::default(),
            Contract::default(),
            Profile::default(),
            Program::Source(source.into()),
        )
    }

    #[must_use]
    pub fn graph(&self) -> Option<&Graph> {
        match &self.program {
            Program::Graph(graph) => Some(graph),
            Program::Source(_) => None,
        }
    }

    pub fn graph_mut(&mut self) -> Option<&mut Graph> {
        match &mut self.program {
            Program::Graph(graph) => Some(graph),
            Program::Source(_) => None,
        }
    }

    /// Return the exact Rebis source this system means.
    ///
    /// Graph-backed systems are lowered through the one existing graph
    /// compiler. Direct source is returned exactly as supplied.
    #[must_use]
    pub fn canonical_source(&self) -> String {
        match &self.program {
            Program::Graph(graph) => crate::spec::compile::graph(graph),
            Program::Source(source) => source.clone(),
        }
    }

    /// Alias for [`Self::canonical_source`].
    #[must_use]
    pub fn source(&self) -> String {
        self.canonical_source()
    }

    /// The strictest declared answer-length guard in the system.
    ///
    /// A guard the host enforces after an answer comes back, so it belongs
    /// to the system rather than to whoever happened to start the run.
    #[must_use]
    pub fn answer_limit(&self) -> Option<u32> {
        match &self.program {
            Program::Graph(graph) => graph.answer_limit(),
            Program::Source(_) => None,
        }
    }

    #[must_use]
    pub fn provenance(&self) -> Provenance {
        match &self.program {
            Program::Graph(graph) => Provenance::Graph {
                nodes: graph.nodes.len(),
                wires: graph.wires.len(),
            },
            Program::Source(_) => Provenance::Authored,
        }
    }

    /// Compile the semantic envelope into a Rebis artifact.
    ///
    /// Compilation does not alter the spec.  Diagnostics include structural
    /// framework issues as well as the Rebis parser and type checker, which
    /// lets an AI builder propose changes without committing an invalid one.
    #[must_use]
    pub fn build(&self) -> Built {
        let source = self.canonical_source();
        let mut diagnostics = self
            .validation_issues()
            .into_iter()
            .map(|issue| format!("{}: {}", issue.path, issue.message))
            .collect::<Vec<_>>();

        match rebis_lang::parse(&source) {
            Ok(program) => diagnostics.extend(
                rebis_lang::typecheck(&program)
                    .into_iter()
                    .map(|diagnostic| diagnostic.message),
            ),
            Err(error) => diagnostics.push(format!("Rebis parse error: {error}")),
        }

        let mut price = crate::spec::cost::of_source(&source);
        if let Program::Graph(graph) = &self.program {
            price.unbounded = graph.has_cycle();
        }

        Built {
            source_hash: source_hash(&source),
            provenance: self.provenance(),
            source,
            diagnostics,
            price,
        }
    }

    /// Validate only the serialised envelope and the graph.
    ///
    /// Rebis parse/type diagnostics are intentionally returned by
    /// [`Self::build`], because direct source is canonical and should not
    /// be normalised merely to validate it.
    #[must_use]
    pub fn validation_issues(&self) -> Vec<ValidationIssue> {
        let mut issues = Vec::new();
        if self.schema_version != SPEC_VERSION {
            issues.push(ValidationIssue::new(
                "schema_version",
                format!(
                    "unsupported system spec version {}; this framework supports {}",
                    self.schema_version, SPEC_VERSION
                ),
            ));
        }

        validate_manifest(&self.manifest, &mut issues);
        validate_contract(&self.contract, &mut issues);
        validate_profile(&self.profile, &mut issues);

        match &self.program {
            Program::Graph(graph) => validate_graph(graph, &mut issues),
            Program::Source(source) if source.trim().is_empty() => issues.push(
                ValidationIssue::new("program.source", "Rebis source must not be empty"),
            ),
            Program::Source(_) => {}
        }
        issues
    }

    pub fn validate(&self) -> Result<(), ValidationErrors> {
        let issues = self.validation_issues();
        if issues.is_empty() {
            Ok(())
        } else {
            Err(ValidationErrors { issues })
        }
    }

    /// Compile and enforce this spec's run profile before it reaches a host.
    pub fn ready(&self) -> Result<Built, SystemError> {
        self.validate().map_err(SystemError::InvalidSpec)?;
        let compiled = self.build();
        self.profile
            .check(&compiled)
            .map_err(SystemError::ProfileRejected)?;
        Ok(compiled)
    }

    /// Apply one edit.
    ///
    /// Edits validate their own target before mutating. Prefer
    /// [`Self::apply_all`] when a whole proposal must land together.
    pub fn apply(&mut self, edit: Edit) -> Result<Done, EditError> {
        let relayout = edit.is_structural() && !edit.places_explicitly();
        let done = edit.apply_to(self)?;
        if relayout {
            self.tidy();
        }
        Ok(done)
    }

    /// Apply a whole proposal atomically: it lands entire, or not at all.
    ///
    /// This is the door a builder agent's turn should come through when the
    /// edits mean something together — a graph half-rewired is worse than a
    /// graph unchanged, because the person now has to work out which half.
    pub fn apply_all<I>(&mut self, edits: I) -> Result<Vec<Done>, EditError>
    where
        I: IntoIterator<Item = Edit>,
    {
        let mut candidate = self.clone();
        let mut outcomes = Vec::new();
        let mut structural = false;
        let mut explicit = false;
        for edit in edits {
            structural |= edit.is_structural();
            explicit |= edit.places_explicitly();
            outcomes.push(edit.apply_to(&mut candidate)?);
        }
        if structural && !explicit {
            candidate.tidy();
        }
        *self = candidate;
        Ok(outcomes)
    }

    /// Apply what can be applied and report the rest.
    ///
    /// The conversational counterpart to [`Self::apply_all`]. A person in a
    /// conversation is better served by four edits landing and one being
    /// explained than by all five vanishing with a paragraph about why —
    /// they can see what happened and say what to do about it. A build
    /// script is not in a conversation, and should use [`Self::apply_all`].
    pub fn apply_each<I>(&mut self, edits: I) -> Applied
    where
        I: IntoIterator<Item = Edit>,
    {
        let mut applied = Applied::default();
        let mut structural = false;
        let mut explicit = false;
        for edit in edits {
            structural |= edit.is_structural();
            explicit |= edit.places_explicitly();
            match edit.apply_to(self) {
                Ok(done) => {
                    if let Some(id) = done.added {
                        applied.added.push(id);
                    }
                    applied.done.push(done.said);
                }
                Err(why) => applied.refused.push(why.to_string()),
            }
        }
        if structural && !explicit {
            self.tidy();
        }
        applied
    }

    /// Lay the graph out so it reads the way it runs — left to right, one
    /// column per depth.
    ///
    /// Called for you after a batch that placed nodes *without* saying
    /// where, and never after one that said. A no-op on authored source,
    /// which has no drawing to tidy.
    pub fn tidy(&mut self) {
        if let Program::Graph(graph) = &mut self.program {
            if !graph.nodes.is_empty() {
                graph.tidy();
            }
        }
    }

    // ── on disk ─────────────────────────────────────────────────────

    /// The extension a system file carries.
    ///
    /// Double-barrelled on purpose: `reviewer.system.json` is a system to a
    /// person scanning a directory and JSON to every tool that will ever
    /// open it, and neither had to be told.
    pub const EXTENSION: &'static str = "system.json";

    /// Serialise, pretty and newline-terminated, for a file a person will
    /// read and a diff someone will review.
    pub fn to_json(&self) -> Result<String, SystemError> {
        let mut json =
            serde_json::to_string_pretty(self).map_err(|e| SystemError::Io(e.to_string()))?;
        json.push('\n');
        Ok(json)
    }

    pub fn from_json(text: &str) -> Result<System, SystemError> {
        serde_json::from_str(text).map_err(|e| SystemError::Io(e.to_string()))
    }

    /// Read a system from a file.
    pub fn load(path: impl AsRef<std::path::Path>) -> Result<System, SystemError> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path)
            .map_err(|e| SystemError::Io(format!("{}: {e}", path.display())))?;
        System::from_json(&text)
    }

    /// Write a system to a file, creating the directory if it is not there.
    ///
    /// Validated first. A framework that will happily write a system it
    /// would refuse to run has just moved the failure to the person who
    /// opens the file next week.
    pub fn save(&self, path: impl AsRef<std::path::Path>) -> Result<(), SystemError> {
        self.validate().map_err(SystemError::InvalidSpec)?;
        let path = path.as_ref();
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)
                .map_err(|e| SystemError::Io(format!("{}: {e}", parent.display())))?;
        }
        write_atomically(path, self.to_json()?.as_bytes())
    }

    /// The filename this system would be saved under in a directory.
    #[must_use]
    pub fn filename(&self) -> String {
        format!("{}.{}", self.manifest.id, System::EXTENSION)
    }
}

/// How a compiled source artifact was obtained.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Provenance {
    /// Lowered from an editable graph.
    Graph { nodes: usize, wires: usize },
    /// Provided as Rebis source and preserved without rewriting.
    Authored,
}

/// The canonical artifact passed to Kaos's normal Rebis run machinery.
///
/// [`Price`] remains the existing language-derived price type rather than a
/// duplicate accounting model.  This artifact is intentionally not
/// serialised: persist the [`System`] and reproduce it when needed.
#[derive(Clone, Debug)]
pub struct Built {
    pub source: String,
    pub diagnostics: Vec<String>,
    pub price: Price,
    /// A deterministic non-cryptographic fingerprint of `source` for caches,
    /// run provenance, and stale-result detection.
    pub source_hash: String,
    pub provenance: Provenance,
}

impl Built {
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.diagnostics.is_empty()
    }
}

/// One structural problem in a specification.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidationIssue {
    pub path: String,
    pub message: String,
}

impl ValidationIssue {
    #[must_use]
    pub fn new(path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            message: message.into(),
        }
    }
}

/// All structural problems found in one pass.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidationErrors {
    pub issues: Vec<ValidationIssue>,
}

impl fmt::Display for ValidationErrors {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.issues.as_slice() {
            [] => write!(formatter, "no validation errors"),
            [issue] => write!(formatter, "{}: {}", issue.path, issue.message),
            [first, rest @ ..] => write!(
                formatter,
                "{}: {} (and {} more)",
                first.path,
                first.message,
                rest.len()
            ),
        }
    }
}

impl Error for ValidationErrors {}

/// Reasons an otherwise compiled artifact does not meet its run profile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileErrors {
    pub violations: Vec<String>,
}

impl fmt::Display for ProfileErrors {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.violations.as_slice() {
            [] => write!(formatter, "no run-profile violations"),
            [violation] => write!(formatter, "{violation}"),
            [first, rest @ ..] => write!(formatter, "{first} (and {} more)", rest.len()),
        }
    }
}

impl Error for ProfileErrors {}

/// Failure while preparing a system for a Kaos run.
#[derive(Clone, Debug)]
pub enum SystemError {
    /// Reading, writing or decoding a system file.
    Io(String),
    InvalidSpec(ValidationErrors),
    ProfileRejected(ProfileErrors),
}

impl fmt::Display for SystemError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SystemError::Io(error) => write!(formatter, "{error}"),
            SystemError::InvalidSpec(error) => write!(formatter, "invalid system: {error}"),
            SystemError::ProfileRejected(error) => {
                write!(formatter, "refused before anything fired: {error}")
            }
        }
    }
}

impl Error for SystemError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            SystemError::Io(_) => None,
            SystemError::InvalidSpec(error) => Some(error),
            SystemError::ProfileRejected(error) => Some(error),
        }
    }
}

/// Write a file by writing a neighbour and renaming it into place.
///
/// A plain write truncates first, so a crash, a full disk or a killed process
/// between truncate and flush leaves a system file that is empty or
/// half-written — and the next thing to open it is a person who has lost
/// work. `rename` within a directory is atomic on every filesystem this runs
/// on: a reader sees either the old file or the new one, never a torn one.
///
/// The staging name carries the process id so two processes saving at once
/// cannot collide, and is removed if the rename fails so a failed save does
/// not leave litter behind.
pub fn write_atomically(path: &std::path::Path, bytes: &[u8]) -> Result<(), SystemError> {
    let staging = path.with_extension(format!("tmp{}", std::process::id()));
    std::fs::write(&staging, bytes)
        .map_err(|e| SystemError::Io(format!("{}: {e}", staging.display())))?;
    std::fs::rename(&staging, path).map_err(|e| {
        let _ = std::fs::remove_file(&staging);
        SystemError::Io(format!("{}: {e}", path.display()))
    })
}

/// Fingerprint Rebis source deterministically without adding a hashing crate.
///
/// This is FNV-1a-64, suitable for cache keys and run provenance, not for
/// adversarial integrity verification.
#[must_use]
pub fn source_hash(source: &str) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in source.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("fnv1a64:{hash:016x}")
}

fn validate_manifest(manifest: &Manifest, issues: &mut Vec<ValidationIssue>) {
    required_text(&manifest.id, "manifest.id", "system identifier", issues);
    // An id becomes a filename — `<id>.system.json`, `<id>.component.json` —
    // and ids arrive from JSON files and from models, neither of which this
    // crate wrote. `../../.ssh/authorized_keys` is a perfectly good string
    // and must not be a perfectly good place to write. Checked here rather
    // than at each write, so there is one rule and nothing can be saved that
    // would not also validate.
    if !manifest.id.trim().is_empty() && !is_safe_id(&manifest.id) {
        issues.push(ValidationIssue::new(
            "manifest.id",
            "a system identifier may hold only letters, digits, `-`, `_` and `.`, may not \
             start with `.`, and may not be `.` or `..` — it is used as a filename",
        ));
    }
    required_text(&manifest.name, "manifest.name", "system name", issues);
    required_text(
        &manifest.version,
        "manifest.version",
        "system release version",
        issues,
    );
    for (index, tag) in manifest.tags.iter().enumerate() {
        required_text(tag, format!("manifest.tags[{index}]"), "tag", issues);
    }
    for key in manifest.metadata.keys() {
        required_text(
            key,
            format!("manifest.metadata[{key:?}]"),
            "metadata key",
            issues,
        );
    }
}

fn validate_contract(contract: &Contract, issues: &mut Vec<ValidationIssue>) {
    validate_contract_fields("contract.inputs", &contract.inputs, issues);
    validate_contract_fields("contract.outputs", &contract.outputs, issues);
    let mut names = BTreeSet::new();
    for (index, expectation) in contract.expectations.iter().enumerate() {
        let path = format!("contract.expectations[{index}]");
        required_text(
            &expectation.name,
            format!("{path}.name"),
            "expectation name",
            issues,
        );
        required_text(
            &expectation.description,
            format!("{path}.description"),
            "expectation description",
            issues,
        );
        let name = expectation.name.trim().to_ascii_lowercase();
        if !name.is_empty() && !names.insert(name) {
            issues.push(ValidationIssue::new(
                format!("{path}.name"),
                "expectation names must be unique",
            ));
        }
    }
}

fn validate_contract_fields(root: &str, fields: &[Field], issues: &mut Vec<ValidationIssue>) {
    let mut names = BTreeSet::new();
    for (index, field) in fields.iter().enumerate() {
        let path = format!("{root}[{index}]");
        required_text(&field.name, format!("{path}.name"), "field name", issues);
        let name = field.name.trim().to_ascii_lowercase();
        if !name.is_empty() && !names.insert(name) {
            issues.push(ValidationIssue::new(
                format!("{path}.name"),
                "field names must be unique within a contract boundary",
            ));
        }
    }
}

fn validate_profile(profile: &Profile, issues: &mut Vec<ValidationIssue>) {
    if profile.call_ceiling == Some(0) {
        issues.push(ValidationIssue::new(
            "profile.call_ceiling",
            "use None for no local ceiling; a ceiling must be at least one call",
        ));
    }
}

fn validate_graph(graph: &Graph, issues: &mut Vec<ValidationIssue>) {
    let mut ids = BTreeSet::new();
    for (index, node) in graph.nodes.iter().enumerate() {
        let path = format!("program.graph.nodes[{index}]");
        if !ids.insert(node.id) {
            issues.push(ValidationIssue::new(
                format!("{path}.id"),
                "node IDs must be unique",
            ));
        }
        if !node.x.is_finite() || !node.y.is_finite() {
            issues.push(ValidationIssue::new(
                format!("{path}.position"),
                "node position must be finite",
            ));
        }
        if !node.label.is_empty() && node.label.trim().is_empty() {
            issues.push(ValidationIssue::new(
                format!("{path}.label"),
                "node label must not be whitespace only",
            ));
        }
        validate_element(&node.element, format!("{path}.element"), issues);
    }

    let mut occupied_inlets = BTreeSet::new();
    for (index, wire) in graph.wires.iter().enumerate() {
        let path = format!("program.graph.wires[{index}]");
        let Some(from) = graph.node(wire.from) else {
            issues.push(ValidationIssue::new(
                format!("{path}.from"),
                format!("source node {} does not exist", wire.from),
            ));
            continue;
        };
        let Some(to) = graph.node(wire.to) else {
            issues.push(ValidationIssue::new(
                format!("{path}.to"),
                format!("target node {} does not exist", wire.to),
            ));
            continue;
        };
        if wire.out >= from.element.outlets() {
            issues.push(ValidationIssue::new(
                format!("{path}.out"),
                format!("source node has {} outlets", from.element.outlets()),
            ));
        }
        if wire.inlet >= to.element.inlets() {
            issues.push(ValidationIssue::new(
                format!("{path}.inlet"),
                format!("target node has {} inlets", to.element.inlets()),
            ));
        }
        if !occupied_inlets.insert((wire.to, wire.inlet)) {
            issues.push(ValidationIssue::new(
                format!("{path}.inlet"),
                "an inlet may have only one incoming wire",
            ));
        }
    }
}

fn validate_element(element: &Element, path: impl AsRef<str>, issues: &mut Vec<ValidationIssue>) {
    let path = path.as_ref();
    match element {
        Element::Source { .. } | Element::Out | Element::Keep | Element::Private => {}
        Element::Agent { brief, .. }
        | Element::Author { brief, .. }
        | Element::Panel { brief, .. }
        | Element::Escalate { brief, .. }
        | Element::Verify { brief, .. }
        | Element::Refine { brief, .. } => {
            required_text(brief, format!("{path}.brief"), "brief", issues)
        }
        Element::Router { question, lean } => {
            required_text(
                question,
                format!("{path}.question"),
                "routing question",
                issues,
            );
            if *lean > 2 {
                issues.push(ValidationIssue::new(
                    format!("{path}.lean"),
                    "route preference must be 0, 1, or 2",
                ));
            }
        }
        Element::Recall { topic } => required_text(topic, format!("{path}.topic"), "topic", issues),
        Element::Recorder { .. } => {}
        Element::Policy(policy) => validate_policy(policy, path, issues),
        Element::Component { id, name, source } => {
            required_text(id, format!("{path}.id"), "component id", issues);
            required_text(name, format!("{path}.name"), "component name", issues);
            required_text(source, format!("{path}.source"), "component source", issues);
        }
    }

    match element {
        Element::Author { scope, .. } if *scope > 3 => issues.push(ValidationIssue::new(
            format!("{path}.scope"),
            "generation scope must be between 0 and 3",
        )),
        Element::Panel { voices, .. } if !(2..=5).contains(voices) => {
            issues.push(ValidationIssue::new(
                format!("{path}.voices"),
                "a panel converges between 2 and 5 voices",
            ))
        }
        Element::Refine { rounds, .. } if !(1..=4).contains(rounds) => {
            issues.push(ValidationIssue::new(
                format!("{path}.rounds"),
                "refinement rounds must be between 1 and 4",
            ))
        }
        _ => {}
    }
}

fn validate_policy(policy: &Policy, path: impl AsRef<str>, issues: &mut Vec<ValidationIssue>) {
    let path = path.as_ref();
    if let Some(context) = &policy.context {
        required_text(context, format!("{path}.context"), "policy context", issues);
    }
    if let Some(gate) = &policy.gate {
        required_text(gate, format!("{path}.gate"), "policy gate", issues);
    }
    if policy.limit == Some(0) {
        issues.push(ValidationIssue::new(
            format!("{path}.limit"),
            "answer limit must be at least one character",
        ));
    }
}

/// Whether an identifier is safe to use as a filename.
///
/// Deliberately a small allowlist rather than a list of things to reject. A
/// denylist of path tricks is a list somebody eventually finds a gap in;
/// "letters, digits, hyphen, underscore, dot" has no gaps to find. The
/// leading-dot rule keeps ids out of the hidden-file namespace, and `.` and
/// `..` are excluded because they name directories rather than files.
#[must_use]
pub fn is_safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id != "."
        && id != ".."
        && !id.starts_with('.')
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn required_text(
    value: &str,
    path: impl Into<String>,
    noun: &str,
    issues: &mut Vec<ValidationIssue>,
) {
    if value.trim().is_empty() {
        issues.push(ValidationIssue::new(
            path,
            format!("{noun} must not be blank"),
        ));
    }
}

fn current_spec_version() -> u16 {
    SPEC_VERSION
}

fn default_manifest_version() -> String {
    "0.1.0".to_string()
}

const fn default_required() -> bool {
    true
}

const fn default_true() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::edit::{parse, Endpoint, Position, Target};
    use crate::spec::{Edit, EditError, Effort};

    fn a_reviewer() -> Graph {
        let mut graph = Graph::new();
        let source = graph.place(
            Element::Source {
                text: "Review this release note".into(),
            },
            0.0,
            0.0,
        );
        let agent = graph.place(
            Element::Agent {
                brief: "Give an accurate, concise review.".into(),
                effort: Effort::Low,
            },
            220.0,
            0.0,
        );
        let output = graph.place(Element::Out, 440.0, 0.0);
        graph.connect(source, 0, agent, 0);
        graph.connect(agent, 0, output, 0);
        graph
    }

    #[test]
    fn a_system_compiles_with_provenance_and_a_stable_fingerprint() {
        let mut system = System::from_graph(a_reviewer());
        system.manifest = Manifest::named("release-review", "Release review");
        system.contract.inputs.push(Field::required(
            "release_note",
            "The proposed release note.",
        ));
        system
            .contract
            .outputs
            .push(Field::required("review", "A concise, accurate review."));

        let built = system.build();
        assert!(built.is_clean(), "{:?}", built.diagnostics);
        assert!(rebis_lang::parse(&built.source).is_ok());
        assert_eq!(built.price.fires, 1);
        assert_eq!(built.provenance, Provenance::Graph { nodes: 3, wires: 2 });
        assert_eq!(built.source_hash, source_hash(&built.source));
        assert!(system.ready().is_ok());
    }

    /// Every policy setting lowers to something the compiler already emits,
    /// so nothing on a policy is a knob that only the framework believes in.
    #[test]
    fn a_policy_lowers_to_real_rebis_and_nothing_decorative() {
        let mut system = System::default();
        let incident = system
            .apply(Edit::Add {
                element: Element::Source {
                    text: "Summarise this incident".into(),
                },
                at: Some(Position::new(0.0, 0.0)),
                label: Some("incident".into()),
            })
            .unwrap()
            .added
            .unwrap();
        let agent = system
            .apply(Edit::Add {
                element: Element::Agent {
                    brief: "draft".into(),
                    effort: Effort::Low,
                },
                at: None,
                label: Some("draft".into()),
            })
            .unwrap()
            .added
            .unwrap();
        let policy = system
            .apply(Edit::Add {
                element: Element::Policy(Policy::default()),
                at: None,
                label: Some("house policy".into()),
            })
            .unwrap()
            .added
            .unwrap();
        let out = system
            .apply(Edit::Add {
                element: Element::Out,
                at: None,
                label: Some("answer".into()),
            })
            .unwrap()
            .added
            .unwrap();

        system
            .apply_all([
                Edit::Connect {
                    from: Endpoint::new(incident, 0),
                    to: Target::Id(agent),
                },
                Edit::Connect {
                    from: Endpoint::new(agent, 0),
                    to: Target::Id(policy),
                },
                Edit::Connect {
                    from: Endpoint::new(policy, 0),
                    to: Target::Id(out),
                },
                Edit::Brief {
                    at: Target::Id(agent),
                    text: "Produce a factual incident summary.".into(),
                },
                Edit::Policy {
                    at: Target::Id(policy),
                    policy: Policy {
                        context: Some("Use the incident-response house style.".into()),
                        gate: Some("Do not invent facts.".into()),
                        effort: Some(Effort::High),
                        limit: Some(900),
                    },
                },
                Edit::Metadata {
                    key: "owner".into(),
                    value: Some("platform".into()),
                },
            ])
            .expect("every edit applies");

        let built = system.build();
        assert!(
            built.is_clean(),
            "{:?}\n{}",
            built.diagnostics,
            built.source
        );
        assert!(built.source.contains("incident-response house style"));
        assert!(built.source.contains("Do not invent facts"));
        assert!(built.source.contains("(: high"));
        assert_eq!(system.answer_limit(), Some(900));
        assert_eq!(
            system.manifest.metadata.get("owner"),
            Some(&"platform".to_string())
        );
    }

    #[test]
    fn a_bad_port_is_refused_without_changing_the_graph() {
        let mut system = System::from_graph(a_reviewer());
        let before = system.graph().unwrap().wires.clone();
        let error = system
            .apply(Edit::Connect {
                // The `out` element has no outlet to wire from.
                from: Endpoint::new(3u32, 0),
                to: Target::Id(2),
            })
            .unwrap_err();
        assert!(
            matches!(error, EditError::BadConnection { .. }),
            "{error:?}"
        );
        assert_eq!(system.graph().unwrap().wires, before);
    }

    /// Authored Rebis is preserved byte for byte. The envelope around it is
    /// still editable, because a system you imported is still a system you
    /// need to be able to name and describe.
    #[test]
    fn authored_source_is_preserved_and_never_rewritten() {
        let source = "(\n  (.)\n)";
        let mut system = System::from_source(source);
        let error = system
            .apply(Edit::Add {
                element: Element::Out,
                at: None,
                label: None,
            })
            .unwrap_err();
        assert!(matches!(error, EditError::NotAGraph { .. }), "{error:?}");
        system
            .apply(Edit::Metadata {
                key: "imported".into(),
                value: Some("true".into()),
            })
            .expect("the envelope is still editable");
        let built = system.build();
        assert_eq!(built.source, source);
        assert_eq!(built.provenance, Provenance::Authored);
    }

    /// A ceiling is checked against a proven floor, so a refusal here is
    /// never a false alarm.
    #[test]
    fn a_profile_enforces_the_provable_call_floor() {
        let mut system = System::from_graph(a_reviewer());
        system.profile.call_ceiling = Some(0);
        assert!(matches!(system.ready(), Err(SystemError::InvalidSpec(_))));

        system.profile.call_ceiling = Some(1);
        assert!(system.ready().is_ok());
    }

    /// A system survives a round trip through a file, which is what makes
    /// it a thing you can commit, review and ship rather than a thing that
    /// exists while a window is open.
    #[test]
    fn a_system_round_trips_through_a_file() {
        let mut system = System::default();
        system
            .apply_all(
                parse(
                    "/name Release Review\n\
                     /about Reads a release note and reviews it.\n\
                     /input note: the proposed release note\n\
                     /expect accurate: nothing in the review is invented\n\
                     /ceiling 4\n\
                     /place source as note\n\
                     /place escalate as review\n\
                     /place out as verdict\n\
                     /wire note -> review\n\
                     /wire review -> verdict",
                )
                .edits,
            )
            .expect("builds");

        let dir = std::env::temp_dir().join(format!("kaos-system-spec-{}", std::process::id()));
        let path = dir.join(system.filename());
        system.save(&path).expect("saved");
        assert_eq!(path.file_name().unwrap(), "release-review.system.json");

        let restored = System::load(&path).expect("loaded");
        assert_eq!(restored.canonical_source(), system.canonical_source());
        assert_eq!(restored.manifest.name, "Release Review");
        assert_eq!(restored.profile.call_ceiling, Some(4));
        assert_eq!(restored.contract.expectations.len(), 1);
        assert_eq!(
            restored.build().source_hash,
            system.build().source_hash,
            "the same system compiles to the same artifact after a round trip"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An id that would escape its directory is refused, in both
    /// directions.
    ///
    /// Ids arrive from JSON files and from models — neither of which this
    /// crate wrote — and become filenames. `../../.ssh/authorized_keys` is a
    /// perfectly good string and must not be a perfectly good place to
    /// write.
    #[test]
    fn an_id_that_could_escape_its_directory_is_refused() {
        for hostile in [
            "../escape",
            "..",
            ".",
            ".hidden",
            "with/slash",
            "with\\backslash",
            "nul\0byte",
            "with space",
        ] {
            assert!(!is_safe_id(hostile), "`{hostile}` was accepted as an id");
            let mut system = System::default();
            system.manifest.id = hostile.to_string();
            assert!(
                system.validate().is_err(),
                "`{hostile}` validated as a system id"
            );
        }
        for ordinary in ["change-reviewer", "release_notes", "v1.2", "a"] {
            assert!(is_safe_id(ordinary), "`{ordinary}` was refused");
        }
    }

    /// A save that fails leaves the file that was there, not a hole where it
    /// used to be.
    ///
    /// The staging file is the whole point: a plain write truncates first, so
    /// an interruption between truncate and flush destroys the previous
    /// version to produce nothing.
    #[test]
    fn a_save_never_leaves_a_half_written_file() {
        let dir = std::env::temp_dir().join(format!("kaos-system-atomic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("room");
        let path = dir.join("s.system.json");

        let first = System {
            manifest: Manifest::named("first", "First"),
            ..System::default()
        };
        first.save(&path).expect("saved");
        let before = std::fs::read_to_string(&path).expect("read");

        // A system that cannot validate is refused before anything is
        // written, so the earlier file is untouched — and no staging file is
        // left behind either.
        let mut invalid = System::default();
        invalid.manifest.id = "../escape".into();
        assert!(invalid.save(&path).is_err());
        assert_eq!(std::fs::read_to_string(&path).expect("read"), before);
        let litter: Vec<_> = std::fs::read_dir(&dir)
            .expect("dir")
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|name| name.contains(".tmp"))
            .collect();
        assert!(litter.is_empty(), "staging files left behind: {litter:?}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A caller that says where a node goes gets it there.
    ///
    /// Relayout is a courtesy to a builder that has no idea where anything
    /// should sit. Applying it to a caller that just supplied coordinates
    /// would throw them away, and the caller would have no way to stop it.
    #[test]
    fn an_explicit_position_survives_the_batch_that_set_it() {
        let mut system = System::default();
        system
            .apply_all([
                Edit::Add {
                    element: Element::Source { text: "ask".into() },
                    at: Some(Position::new(410.0, 275.0)),
                    label: Some("ask".into()),
                },
                Edit::Add {
                    element: Element::Out,
                    at: Some(Position::new(900.0, 275.0)),
                    label: Some("answer".into()),
                },
                Edit::Connect {
                    from: Endpoint::of("ask"),
                    to: Target::named("answer"),
                },
            ])
            .expect("applies");
        let graph = system.graph().expect("a graph");
        let at = |name: &str| {
            let node = graph.node(graph.find(name).expect(name)).expect(name);
            (node.x, node.y)
        };
        assert_eq!(at("ask"), (410.0, 275.0));
        assert_eq!(at("answer"), (900.0, 275.0));
    }

    /// And a builder that says nothing gets a drawing that reads the way it
    /// runs, without having to ask.
    #[test]
    fn a_batch_that_says_nothing_is_laid_out_for_it() {
        let mut system = System::default();
        system
            .apply_all(
                parse(
                    "/place source as ask\n\
                     /place escalate as work\n\
                     /place out as answer\n\
                     /wire ask -> work\n\
                     /wire work -> answer",
                )
                .edits,
            )
            .expect("applies");
        let graph = system.graph().expect("a graph");
        let x = |name: &str| graph.node(graph.find(name).expect(name)).unwrap().x;
        assert!(x("ask") < x("work") && x("work") < x("answer"));
    }

    /// A system that would be refused is not written to disk. Saving one
    /// only moves the failure to whoever opens the file next.
    #[test]
    fn an_invalid_system_is_not_written() {
        let mut system = System::default();
        system.manifest.id = String::new();
        let dir = std::env::temp_dir().join(format!("kaos-system-bad-{}", std::process::id()));
        assert!(system.save(dir.join("bad.system.json")).is_err());
        assert!(!dir.join("bad.system.json").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
