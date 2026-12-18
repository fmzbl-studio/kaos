//! Persistent, non-secret Kaos configuration.
//!
//! On the first run Kaos creates `~/.config/kaos/config` (honouring
//! `XDG_CONFIG_HOME`) with every supported setting and its effective default.
//! Existing files are never replaced or automatically rewritten. Values seed
//! the process environment without overriding an explicit shell export.
//!
//! [`CONFIG_DOCS`] is the machine-readable reference for the same settings.
//! The terminal help, visual Settings tab, generated defaults file, and the
//! configuration guide should agree with this inventory. Secrets and private
//! child-process transport variables deliberately remain outside this module.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Every persistent, user-facing setting understood by Kaos. Runtime transport
/// variables (`KAOS_SESSION`, `KAOS_RESUME`, `KAOS_FOLD`) and provider secrets
/// intentionally live elsewhere.
/// Environment values that are NOT persistent settings.
///
/// Credentials, private child-process flags, and hosted-run transport paths.
/// They are documented so a reader can tell the difference between a setting
/// they can save and a value supplied by a parent process, a credentials store,
/// or the run transport — and so that nothing kaos reads is invisible.
///
/// Kept here rather than in a frontend because both frontends need it. It lived
/// in the visual settings pane, which meant the terminal never showed it and
/// the two inventories could drift apart with nothing to notice.
///
/// **Never write a credential here into the config file.** That is the whole
/// reason this list is separate from [`CONFIG_DOCS`]: these are read from the
/// environment and must stay there.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EnvironmentDoc {
    pub key: &'static str,
    pub details: &'static str,
}

pub const ENVIRONMENT_DOCS: &[EnvironmentDoc] = &[
    EnvironmentDoc {
        key: "KAOS_RUN_GRAPH_FIXTURE",
        details: "Test-only. A run graph file the kaos-visual run-graph render test draws instead of its built-in fixture (with KAOS_LAYOUT_SHOTS set, to look at a real run's PNGs).",
    },
    EnvironmentDoc {
        key: "KAOS_RUN_GRAPH_NEEDLE",
        details: "Test-only. The search text the kaos-visual run-graph render test highlights in a focused call's log; unset, `exit`.",
    },
    EnvironmentDoc {
        key: "KAOS_SELF_BIND_ROLE",
        details: "Test-only. Set to `run` by the processes self-registration test to make a child copy of the test binary play a shell-launched run: it registers itself and binds its redirected output to the registry. Never set outside that test.",
    },
    EnvironmentDoc {
        key: "KAOS_RUN_GRAPH",
        details: "Where a `kaos rebis run` writes its live run graph (every branch, model call, tool step, line of output and join, as it happens), read by `kaos rebis watch`, the TUI and the visual desk. Unset, ~/.kaos/runs/graphs/<pid>.graph. The run announces the path as a `graph PATH` line on its stream.",
    },
    EnvironmentDoc {
        key: "KAOS_RUN_GRAPH_CONTINUE",
        details: "Run transport. Set by a run to its own pid so that, restarted in place by --auto (same pid), it appends to its run graph instead of starting a new one. A child run has another pid and ignores it. Never set by hand.",
    },
    EnvironmentDoc {
        key: "KAOS_PROGRAM_CONFIG",
        details: "Which config.rebis a `kaos rebis run` uses: a path names one explicitly, and off (or none, 0, false) ignores config.rebis entirely. Unset, the nearest config.rebis in the program's directory or above is used. The --config=PATH and --no-config flags do the same for one invocation.",
    },
    EnvironmentDoc {
        key: "KAOS_VISUAL_BACKEND",
        details: "Linux native-window backend: auto (default), x11, or wayland. Auto prefers X11/XWayland when both display transports are advertised; Wayland-only desktops keep normal backend selection. Set before launching kaos visual.",
    },
    EnvironmentDoc {
        key: "KAOS_DIAGNOSTICS_DIR",
        details: "Directory for crash.log and slow-frame performance.jsonl, normally ~/.kaos. Diagnostic tests set a private directory. Performance records contain stage timings rather than conversation text.",
    },
    EnvironmentDoc {
        key: "KAOS_HANDBOOK_ISOLATED",
        details: "Test-only. Confirms that handbook screenshot fixtures are running with isolated session, process, and Pleroma directories before they create demonstration content.",
    },
    EnvironmentDoc {
        key: "KAOS_HANDBOOK_SHOTS",
        details: "Test-only. Destination directory for rendered handbook screenshots from the opt-in visual screenshot fixture.",
    },
    EnvironmentDoc {
        key: "KAOS_TEST_ABRAXAS_MODE",
        details: "Test-only. Selects the private supervisor/worker fixture mode for the detached Abraxas process regression test.",
    },
    EnvironmentDoc {
        key: "KAOS_TEST_PINNED_WINDOW",
        details: "Test-only. Set when the kaos-agent context-window test re-runs itself with KAOS_NUM_CTX pinned, so the re-run asserts the pinned value instead of re-spawning. Never set by hand.",
    },
    EnvironmentDoc {
        key: "KAOS_LOCAL_API_KEY",
        details: "Optional bearer key for the local OpenAI-compatible endpoint configured by KAOS_LOCAL_MODEL and KAOS_LOCAL_URL. Environment-only so it is never written to the config file in plain text; unset falls back to OPENAI_API_KEY when present, else the placeholder local. Many local servers ignore the bearer token.",
    },
    EnvironmentDoc {
        key: "KAOS_CONFIG_DOC",
        details: "Test-only. Overrides the path to CONFIGURATION.md for kaos-visual's documentation-enumeration guard; the red/green test sets it to a scratch copy. Never set by hand.",
    },
    EnvironmentDoc {
        key: "KAOS_LIVE_MODEL",
        details: "Test-only. The model the live end-to-end Abraxas test asks (`cargo test -p kaos-visual --lib live_abraxas -- --ignored`), e.g. an ollama: selector; unset, that test does nothing. Everything it touches is in scratch stores.",
    },
    EnvironmentDoc {
        key: "KAOS_LIVE_AUTO",
        details: "Test-only. 1 runs the live Abraxas test with Auto-accept ticked (it waits until the Pleroma holds what was asked for); otherwise unticked (it checks the plan waits in the tray).",
    },
    EnvironmentDoc {
        key: "KAOS_ABRAXAS_BACKGROUND",
        details: "Set by the window for an Abraxas worker, not by hand. 1 when \"Keep working when closed\" is ticked (or the turn is a scheduled one): the worker may outlive the window that started it. Otherwise the worker ends when that window closes.",
    },
    EnvironmentDoc {
        key: "KAOS_ABRAXAS_AUTO_ACCEPT",
        details: "Set by the window for an Abraxas worker, not by hand. 1 when Auto-accept is ticked: Abraxas is told its rites will be applied as soon as they plan, so it does not ask for an approval nobody will give.",
    },
    EnvironmentDoc {
        key: "KAOS_MEMDEX_STORES",
        details: "Set by a host for an agent it spawns, not by hand. A path list (like PATH) of memdex stores whose keys (m:3f9a1c2b) the agent's `recall` also resolves — a God agent is given its universe's memory store, so the keys its prompt's MEMORY INDEX shows fetch whole in its own process. See docs/MEMDEX.md.",
    },
    EnvironmentDoc {
        key: "KAOS_INFERENCE_SCOPE",
        details: "Private multiverse registry path passed to a child process. Its local one-model-call-at-a-time marker is ORed with the machine-wide KAOS_SEQUENTIAL switch for each Ollama call.",
    },
    EnvironmentDoc {
        key: "KAOS_SKY_SHOTS",
        details: "Test-only. A directory where the kaos-visual shot tests (`cargo test -p kaos-visual --lib shots`) write headless PNG renders of the Pleroma map, the Home page and the header, in both themes. Unset, those tests do nothing.",
    },
    EnvironmentDoc {
        key: "KAOS_LAYOUT_SHOTS",
        details: "Test-only. A directory where the kaos-visual multiverse layout tests (`cargo test -p kaos-visual --lib`) write PNG renders of the views they resize — the chain rungs, the map inspector and its card, the patch dock — one per width, both themes where they draw them. Unset, those tests do nothing.",
    },
    EnvironmentDoc {
        key: "KAOS_FEED_SHOTS",
        details: "Test-only. A directory where the kaos-visual composer layout test (`incoming_messages_sit_beside_or_above_chat_with_one_composer`) writes PNG renders of the feed at each width it sweeps, one per theme. Unset, the test does nothing.",
    },
    EnvironmentDoc {
        key: "KAOS_LOOM_SHOT",
        details: "Test-only. A comma-separated list of case names the kaos-visual loom screenshot tests render alone instead of the whole suite; one bare name has the same effect. Unset, every case renders.",
    },
    EnvironmentDoc {
        key: "KAOS_TIMESTAMP_AT",
        details: "Test-only. Set by the timestamp tests on the test binary they re-execute: a Unix time in seconds the child reports as if it were now, so date rendering is checked across time zones and DST. Never set by hand.",
    },
    EnvironmentDoc {
        key: "KAOS_BENCH_TRACE",
        details: "Test-only. How many trace lines each model turn carries in the kaos-visual long-chat frame-cost benchmark (`cargo test -p kaos-visual --release frame_cost_of_a_long_chat -- --ignored`); unset, 40.",
    },
    EnvironmentDoc {
        key: "KAOS_MIC_OUT",
        details: "Test-only. Where the kaos-visual microphone test (`record_to_a_file`, ignored by default) writes what it recorded, as 16 kHz mono WAV.",
    },
    EnvironmentDoc {
        key: "KAOS_MIC_SECONDS",
        details: "Test-only. How long that microphone test records; unset, 5 seconds.",
    },
    EnvironmentDoc {
        key: "KAOS_STT_SAMPLE",
        details: "Test-only. A 16 kHz mono WAV the transcription tests (`a_recording_becomes_words`, `a_recording_becomes_words_for_free`, ignored by default) turn into words.",
    },
    EnvironmentDoc {
        key: "KAOS_APP_WINDOW",
        details: "The pid of the Kaos window `kaos app …` drives. Set by the window for the Abraxas turns it starts, so they control that window; unset, `kaos app` picks the most recently active live window. Commands go through the window's inbox under the process registry (`app/<pid>/`).",
    },
    EnvironmentDoc {
        key: "KAOS_ABRAXAS_SCHEDULE_ID",
        details: "Private scheduled-child identifier. Lets a running Abraxas occurrence cancel its future repetitions without interrupting its current result.",
    },
    EnvironmentDoc {
        key: "KAOS_ABRAXAS_CONTEXT",
        details: "Private JSON scheduler context passed to Abraxas children: registry, universe, model, workspace and executable. Nested schedules inherit this context instead of the currently open universe.",
    },
    EnvironmentDoc {
        key: "KAOS_TELEGRAM_BOT_TOKEN",
        details: "Telegram bot credential (feature telegram). Overrides the private Telegram configuration; never store it in the ordinary Kaos config. Configure it with `kaos telegram` or `kaos telegram visual`.",
    },
    EnvironmentDoc {
        key: "KAOS_TELEGRAM_ALLOWED_USERS",
        details: "Comma-separated positive Telegram user IDs allowed to control Kaos in private chats. Overrides the private Telegram configuration's approved users (feature telegram).",
    },
    EnvironmentDoc {
        key: "KAOS_AUDIT_MODEL",
        details: "Model for the explicitly enabled live agent audit test; defaults to llama3.2:3b. This test-harness override is not a persistent preference.",
    },
    EnvironmentDoc {
        key: "OPENAI_API_KEY",
        details: "OpenAI credential; use visual Settings > API keys, `kaos auth`, or an explicit shell export, never the persistent config.",
    },
    EnvironmentDoc {
        key: "ANTHROPIC_API_KEY",
        details: "Anthropic API credential; the Claude subscription CLI uses `claude login` instead. The OpenAI key is likewise the metered route only \u{2014} `codex` uses `codex login`.",
    },
    EnvironmentDoc {
        key: "OPENROUTER_API_KEY",
        details: "OpenRouter credential; use visual Settings > API keys, `kaos auth`, or an explicit shell export.",
    },
    EnvironmentDoc {
        key: "KAOS_HOME",
        details: "Where Kaos keeps what it keeps \u{2014} saved systems, published components and studio sessions. Defaults to `~/.kaos`. Environment-only rather than a persistent setting, because a setting that lives inside the directory it relocates cannot be read before the directory is found.",
    },
    EnvironmentDoc {
        key: "KAOS_CONFORMANCE_MODEL",
        details: "Overrides the model the conformance suite runs against; a test-harness setting rather than a preference, so it is not persisted.",
    },
    EnvironmentDoc {
        key: "KAOS_MEMORY_FIRST",
        details: "Memory first for agent observations (default on): a read-only command or file read whose inputs are unchanged since an identical run is answered from the workspace's memdex instead of running again. `0` runs everything. See docs/MEMDEX.md.",
    },
    EnvironmentDoc {
        key: "KAOS_SESSION_DIR",
        details: "Redirects the saved-conversation store away from `~/.kaos/sessions`. Not a preference — it is what keeps a test suite, or a throwaway experiment, out of a real chat history.",
    },
    EnvironmentDoc {
        key: "KAOS_HISTORY_DIR",
        details: "Redirects the visual chat input-history files away from the user's home directory. Test-only callers set it to a scratch directory so sent prompts cannot alter a real history.",
    },
    EnvironmentDoc {
        key: "KAOS_FOLD",
        details: "Private child-process flag that asks the terminal parent to render foldable progress groups.",
    },
    EnvironmentDoc {
        key: "KAOS_SESSION",
        details: "Private session identifier passed to child chats so transcripts can be resumed.",
    },
    EnvironmentDoc {
        key: "KAOS_RESUME",
        details: "Private child-process flag selecting resume versus create for a chat session.",
    },
    EnvironmentDoc {
        key: "KAOS_RAW_CHAT_TASK_STDIN",
        details: "Private flag selecting a raw task from standard input for visual and terminal chat.",
    },
    EnvironmentDoc {
        key: "KAOS_STARTUP_TRACE",
        details: "Print native-window startup phase timings to standard error for local performance diagnosis.",
    },
    EnvironmentDoc {
        key: "KAOS_STREAM",
        details: "Set to 0 to read hosted replies whole instead of streaming them, for a compatible server that streams badly.",
    },
    EnvironmentDoc {
        key: "KAOS_STREAM_IDLE_S",
        details: "Seconds a streamed reply may be silent before the connection counts as dead and the call is retried (default 180).",
    },
    EnvironmentDoc {
        key: "KAOS_CHAT_OUTPUT",
        details: "Private flag requesting a clean assistant-only response from a child chat.",
    },
    EnvironmentDoc {
        key: "KAOS_CHAT_TRACE",
        details: "Private flag requesting visible model and tool work alongside the clean chat response; front ends render it as collapsible sections.",
    },
    EnvironmentDoc {
        key: "KAOS_PAUSE_ON_TRANSIENT",
        details: "Hosted-run transport flag enabling continuation-safe pauses after retryable model failures.",
    },
    EnvironmentDoc {
        key: "KAOS_RUN_PROCESS_GROUP",
        details: "Hosted-run transport flag that lets pause and cancellation include command descendants.",
    },
    EnvironmentDoc {
        key: "KAOS_REBIS_CHECKPOINT",
        details: "Private path for the Rebis prompt journal used to resume an interrupted hosted run.",
    },
    EnvironmentDoc {
        key: "KAOS_REBIS_DIRECTIVE",
        details: "Private path for supervisor directives sent to a live Rebis child.",
    },
    EnvironmentDoc {
        key: "KAOS_REBIS_INLET",
        details: "Private path for user input delivered to a live Rebis child.",
    },
    EnvironmentDoc {
        key: "KAOS_REBIS_NEST",
        details: "Private path by which a live Rebis child asks for runs beneath its own.",
    },
    EnvironmentDoc {
        key: "KAOS_RUN_SANDBOX",
        details: "Private path to the directory holding one run — its program, journal, and channels — which the child files against its own registry record so any later Kaos can pick the run up.",
    },
    EnvironmentDoc {
        key: "KAOS_AGENT_INBOX",
        details: "Private path by which a message typed while a turn is running reaches that turn, taken at the agent's next tool boundary.",
    },
    EnvironmentDoc {
        key: "KAOS_GOD_AGENT",
        details: "Private child-process flag marking a run as one turn of a God's being, so the terminal answers through the God agent loop rather than the ordinary chat path.",
    },
    EnvironmentDoc {
        key: "KAOS_GOD_REQUEST_DIR",
        details: "Private path a God's manager writes its requests into. Its presence is also what makes the being a manager rather than a worker: a manager answers, and asks for commands to be run on its behalf, instead of running them itself.",
    },
    EnvironmentDoc {
        key: "KAOS_GOD_TRACE_PATH",
        details: "Private path the complete trace of one God turn — every model and tool line — is written to, so the workspace can show the turn's work after it ends.",
    },
    EnvironmentDoc {
        key: "KAOS_HINTS",
        details: "Private allowance of hint shots a God's worker was granted by its universe, as <shots>/<every>: the run starts with that many and one returns every <every> steps.",
    },
    EnvironmentDoc {
        key: "KAOS_HINT_MODEL",
        details: "Private model that answers a God worker's hint shots. Empty means the worker's own model.",
    },
    EnvironmentDoc {
        key: "KAOS_DOMINION",
        details: "Environment-only. `0`, `off`, `false` or `no` stops beings on this machine casting mysteries: a Pleroma is only changed by the person, who asks Abraxas directly.",
    },
    EnvironmentDoc {
        key: "KAOS_HOST_TURN_BUDGET_S",
        details: "Environment-only. Host-wide wall-clock ceiling, in seconds, for any dispatched turn: the god pin wins, then KAOS_AGENT_TURN_BUDGET_S, then this, then 240.",
    },
    EnvironmentDoc {
        key: "KAOS_PLANE_IDLE_S",
        details: "Environment-only. Idle seconds after which a host may dissolve an imaginary plane; defaults to six hours. Raise it to keep a long-running plane alive between looks.",
    },
    EnvironmentDoc {
        key: "KAOS_TELEGRAM_API_URL",
        details: "Environment-only. Points the Telegram bot at a local Bot API server or test stub (https://, http://127.0.0.1 or http://localhost only); unset, api.telegram.org is used.",
    },
    EnvironmentDoc {
        key: "KAOS_TELEGRAM_E2E_BIN",
        details: "Test-only. Path of the `kaos` binary the ignored Telegram end-to-end tests run (required by them); unset, those tests do nothing.",
    },
    EnvironmentDoc {
        key: "KAOS_TELEGRAM_E2E_MODEL",
        details: "Test-only. Model the ignored Telegram end-to-end tests answer with; unset they use a cheap simulator, so no model is spent by default.",
    },
    EnvironmentDoc {
        key: "KAOS_TELEGRAM_E2E_REQUEST",
        details: "Test-only. First message the ignored Telegram end-to-end tests send; defaults to \"Hello from Telegram. What is in this multiverse?\".",
    },
    EnvironmentDoc {
        key: "KAOS_TELEGRAM_SHOTS",
        details: "Test-only. Directory where the Telegram window tests write their headless PNG screenshots; unset, those tests do nothing.",
    },
    EnvironmentDoc {
        key: "KAOS_TELEGRAM_UPGRADED",
        details: "Set by the Telegram service during a self-upgrade, not by hand: the fresh binary reads and removes it, then publishes \"Now running the new build\" in the chat.",
    },
    EnvironmentDoc {
        key: "KAOS_BRIDGE_SCREENS",
        details: "Pins the bridge's monitors for a test or screenshot: overrides real display discovery with a monitor list, `WxH+X+Y` per monitor, comma-separated, in points, first listed primary. Unset, monitors are discovered from X11.",
    },
];

pub const CONFIG_KEYS: &[&str] = &[
    "theme",
    "vim_mode",
    "KAOS_CHAOS",
    "KAOS_COLLECTION_FETCH",
    "REBIS_COLLECTION_PATH",
    "KAOS_BIN",
    "KAOS_AUTO",
    "KAOS_AUTO_ATTEMPTS",
    "KAOS_CHAOS_EXPERT",
    "KAOS_CHAOS_FAST",
    "KAOS_CHAOS_CHEAP",
    "KAOS_CHAOS_DEPTH",
    "KAOS_CHAOS_ATTEMPTS",
    "KAOS_CHAOS_BUDGET",
    "KAOS_MODEL",
    "KAOS_THINK",
    "KAOS_TIMEOUT_S",
    "KAOS_CHAT_TIMEOUT_S",
    "KAOS_ABRAXAS_TIMEOUT_S",
    "KAOS_ABRAXAS_STEPS",
    "KAOS_ABRAXAS_WORK_TIMEOUT_S",
    "KAOS_ABRAXAS_ATTEMPTS",
    "KAOS_MODEL_CONTEXT_TOKENS",
    "KAOS_CHAT_WINDOW_BYTES",
    "KAOS_CHAT_ANCHOR_BYTES",
    "KAOS_AGENT_CONTEXT_BYTES",
    "KAOS_AGENT_NO_FOLD",
    "KAOS_AGENT_THINK",
    "KAOS_VISUAL_MEMORY",
    "KAOS_VISUAL_MEMORY_BYTES",
    "KAOS_VISUAL_MEMORY_DIR",
    "KAOS_AGENT_TURN_TOKENS",
    "KAOS_AGENT_TURN_BUDGET_S",
    "KAOS_COMMAND_BUDGET",
    "KAOS_PROGRESS_MODEL",
    "KAOS_PROGRESS_EVERY_S",
    "KAOS_SEQUENTIAL",
    "KAOS_DISPATCH_SEQUENTIAL",
    "KAOS_PRETTY",
    "KAOS_THEURGY_MODEL",
    "KAOS_GENESIS_THINK_EVERY_S",
    "KAOS_MIC_ALLOWED",
    "KAOS_WAKE",
    "KAOS_STT_MODEL",
    "KAOS_TTS_MODEL",
    "KAOS_VOICE_MUTE",
    "KAOS_MAX_RETRIES",
    "KAOS_MAX_TOKENS",
    "KAOS_NUM_PREDICT",
    "KAOS_NUM_CTX",
    "KAOS_OLLAMA_KEEP_ALIVE",
    "KAOS_FABLE_FALLBACK_MODEL",
    "KAOS_PROVIDER_SORT",
    "KAOS_PROVIDER_ONLY",
    "KAOS_ROUTE_ALLOW",
    "OPENAI_BASE_URL",
    "KAOS_LOCAL_MODEL",
    "KAOS_LOCAL_URL",
    "OPENROUTER_BASE_URL",
    "OLLAMA_HOST",
    "KAOS_MAX_STEPS",
    "KAOS_MAX_AGENT_STEPS",
    "KAOS_HAND",
    "KAOS_PROTECT",
    "KAOS_NO_FORGE",
    "KAOS_NO_DREAM",
    "KAOS_NO_PARADIGM",
    "KAOS_ALLOW_TOOLS",
    "KAOS_MYTH",
    "KAOS_K",
    "KAOS_AGENTIC",
    "KAOS_ARENA",
    "KAOS_MAX_CONCURRENCY",
    "KAOS_BASH_TIMEOUT_S",
    "KAOS_MAX_BASH_TIMEOUT_S",
    "KAOS_LOAD_ROOTS",
    "KAOS_LOAD_ANYWHERE",
    "KAOS_ALLOW_SUDO",
    "KAOS_FULL_MACHINE_ACCESS",
    "KAOS_GATE",
    "KAOS_GATE_TIMEOUT_S",
    "KAOS_QUIET",
    "KAOS_SEARCH",
    "KAOS_SEARCH_RESULTS",
    "KAOS_SEARCH_SNIPPETS",
    "KAOS_SEARCH_SNIPPET_CHARS",
    "KAOS_UNIT",
    "KAOS_BASE",
    "KAOS_RUNGS",
    "KAOS_REBIS_MAX_EXPANSIONS",
    "KAOS_REBIS_MAX_MODULES",
    "KAOS_REBIS_MAX_CONTEXT_VISITS",
    "KAOS_REBIS_MAX_CALLS",
    "KAOS_REBIS_MAX_CONCURRENCY",
    "KAOS_REBIS_GIT_WORKTREES",
    "KAOS_REBIS_SHARED_PARALLEL",
    "KAOS_REBIS_TIMEOUT_S",
    "KAOS_REBIS_RESTART",
    "KAOS_REBIS_MAX_RECOVERIES",
    "KAOS_REBIS_KNOWLEDGE",
    "KAOS_DEBUG",
];

/// The kind of value a configuration entry accepts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ValueKind {
    /// A small closed set such as `dark` or `light`.
    Choice,
    /// A truth value written as `0`, `1`, `false`, or `true`.
    Boolean,
    /// An empty value has a third meaning in addition to true and false.
    TriState,
    /// A non-negative count or tuning value.
    Integer,
    /// A wall-clock duration expressed in seconds.
    DurationSeconds,
    /// A model name, path, list, or other free-form value.
    Text,
    /// A provider endpoint URL.
    Url,
    /// A Rebis expression evaluated by a Kaos host.
    Expression,
}

impl ValueKind {
    /// Short type text suitable for compact settings interfaces.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Choice => "choice",
            Self::Boolean => "boolean",
            Self::TriState => "tri-state",
            Self::Integer => "integer",
            Self::DurationSeconds => "seconds",
            Self::Text => "text",
            Self::Url => "URL",
            Self::Expression => "Rebis expression",
        }
    }
}

/// Documentation for one persistent, non-secret setting.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ConfigDoc {
    /// The exact key written to the config file or exported to a child.
    pub key: &'static str,
    /// The input shape accepted by the setting.
    pub kind: ValueKind,
    /// A one-line explanation for filtered settings lists.
    pub summary: &'static str,
    /// The operational behavior and important edge cases.
    pub details: &'static str,
    /// A copyable example, including the key for clarity.
    pub example: &'static str,
}

/// Complete metadata for every key in [`CONFIG_KEYS`].
pub const CONFIG_DOCS: &[ConfigDoc] = &[
    ConfigDoc {
        key: "REBIS_COLLECTION_PATH",
        kind: ValueKind::Text,
        summary: "Rebis module collection directory.",
        details: "Optional collection root or modules directory used to discover source-only imports. Empty uses automatic discovery. Applies to newly launched programs.",
        example: "REBIS_COLLECTION_PATH = /path/to/rebis-collection/modules",
    },
    ConfigDoc {
        key: "KAOS_BIN",
        kind: ValueKind::Text,
        summary: "Kaos executable used for child runs.",
        details: "Optional path to the Kaos terminal executable launched by the visual app. Empty uses automatic discovery. Applies to newly launched child processes.",
        example: "KAOS_BIN = /path/to/kaos",
    },
    ConfigDoc {
        key: "theme",
        kind: ValueKind::Choice,
        summary: "Palette used by terminal and visual surfaces.",
        details: "Accepts `dark` or `light`. It is file-backed rather than exported as an environment variable and the visual control applies it immediately.",
        example: "theme = light",
    },
    ConfigDoc {
        key: "vim_mode",
        kind: ValueKind::Boolean,
        summary: "Default Vim-style editing bindings.",
        details: "Controls the default embedded Rebis editor mode in terminal and visual surfaces. Existing editor panes may keep their current mode until reopened.",
        example: "vim_mode = true",
    },
    ConfigDoc {
        key: "KAOS_CHAOS",
        kind: ValueKind::Boolean,
        summary: "Compose the work as a Rebis program before running it.",
        details: "Off, an agent is handed the intent and works it. On, the intent is first written as a Rebis program and the program is what runs — so the cost can be read off the page, and the result is an artifact you can edit, save to the sigil wall, and run again. It applies to Rebis runs and sigil stacks, and every child process inherits it. It does NOT apply to a chat: a conversational turn is always composed, whatever this says, because the stance was measured rather than preferred and because a process-global variable is the wrong place to keep a per-conversation choice. On by default: composition costs one model call before any work starts, and that is a price worth paying every time rather than a stance to opt into. Unbound chaos:expert/fast/cheap roles resolve to KAOS_MODEL rather than a Claude default, so turning this on cannot silently route calls to a different provider than everything else already uses.",
        example: "KAOS_CHAOS = true",
    },
    ConfigDoc {
        key: "KAOS_COLLECTION_FETCH",
        kind: ValueKind::Boolean,
        summary: "Fetch the Rebis module collection when it is not present.",
        details: "The collection is its own repository, `fmzbl/rebis-collection`, and kaos fetches it into `~/.kaos/rebis-collection` once, at startup, when nothing else already answers \u{2014} `REBIS_COLLECTION_PATH`, a project carrying its own `modules/`, or a checkout beside this one all take precedence, because each of those is somebody being specific. Shallow, since this is a library to read rather than a repository to work in. On by default. Turn it off on a machine with no route to GitHub, where the attempt is a delay that buys nothing, or for a build that must be reproducible from what it already has. A failure is never fatal: an import that cannot be resolved is reported as the diagnostic it is.",
        example: "KAOS_COLLECTION_FETCH = false",
    },
    ConfigDoc {
        key: "KAOS_AUTO",
        kind: ValueKind::Boolean,
        summary: "Heal failures instead of pausing for you.",
        details: "Off, work that fails settles into a paused, resumable state and waits for a person \u{2014} correct when someone is watching, and overnight it is work that did nothing. On, authority is granted up front and a failed step is retried from its checkpoint, so prompts that already answered are not paid for twice, backing off along the Fibonacci sequence up to KAOS_AUTO_ATTEMPTS. It never answers an `&` port and never retries a refused gate: a question for a person stays a question, and a verdict stays a verdict. Every child inherits the stance, so a run and the runs it opens beneath itself heal alike.",
        example: "KAOS_AUTO = true",
    },
    ConfigDoc {
        key: "KAOS_AUTO_ATTEMPTS",
        kind: ValueKind::Text,
        summary: "How many times full auto may heal one piece of work.",
        details: "Six by default, which with the Fibonacci backoff is a little over four minutes of trying. Sized against the failures it is for \u{2014} a transient provider error, a killed child, a step that answered nothing \u{2014} which clear in seconds or not at all. Work that has failed six times with growing gaps is not unlucky; something about it is wrong, and a paused run with its reason still on it is more use than another hour of spending. `0` disables healing without changing the stance, which is how to tell whether the healing is what is going wrong.",
        example: "KAOS_AUTO_ATTEMPTS = 6",
    },
    ConfigDoc {
        key: "KAOS_CHAOS_EXPERT",
        kind: ValueKind::Text,
        summary: "The mind `chaos:expert` names.",
        details: "A chaos program names the minds it needs by ROLE rather than by provider: `(/ chaos:expert \"...\")` says a stage needs the hard mind, and this setting says which model that is here. It takes the same selectors as `KAOS_MODEL`. Unset it resolves to `KAOS_MODEL` — or to `sim` when `KAOS_MODEL` itself names a role, so the three can never close on each other. A value naming a role itself is refused for the same reason.",
        example: "KAOS_CHAOS_EXPERT = claude:opus5",
    },
    ConfigDoc {
        key: "KAOS_CHAOS_FAST",
        kind: ValueKind::Text,
        summary: "The mind `chaos:fast` names.",
        details: "The quick mind, for the stages of a chaos program that restate, format or answer in one token rather than deliberate. Same selectors as `KAOS_MODEL`; unset it resolves to `KAOS_MODEL` — or to `sim` when `KAOS_MODEL` itself names a role.",
        example: "KAOS_CHAOS_FAST = claude:haiku",
    },
    ConfigDoc {
        key: "KAOS_CHAOS_CHEAP",
        kind: ValueKind::Text,
        summary: "The mind `chaos:cheap` names.",
        details: "The cheap mind that still THINKS \u{2014} what a judge, a gate or a verification wants, where the work is deciding about text somebody else already wrote. Spelled `chaos:cheap` or `chaos:thinking`; same selectors as `KAOS_MODEL`, and unset it resolves to `KAOS_MODEL` \u{2014} or to `sim` when `KAOS_MODEL` itself names a role.",
        example: "KAOS_CHAOS_CHEAP = claude:sonnet",
    },
    ConfigDoc {
        key: "KAOS_CHAOS_DEPTH",
        kind: ValueKind::Choice,
        summary: "How much of chaos mode's own panel/judge machinery a turn runs.",
        details: "Accepts `escalate` (the default: one attempt, a triage of it, and a panel only on a turn the triage doubts — every other depth is a product that pays for all its branches on every turn, and this is the coproduct that pays for the second look only where it is wanted), `panel` (attempts plus a fixed judge, on every turn), `full` (brief, then panel, then verify, then a gate), `adaptive` (one firing writes a two-stage work-then-check program and that is the whole turn — KAOS_CHAOS_ATTEMPTS and the framing pool do not apply to this depth, since there are no pre-run attempts to vary), or `generative` (the same attempts panel runs, converged by a mediator that itself writes the convergence instead of a fixed judge, scoped to a knowledge graph of just an arrow, a backflow, and a definition). Ordinary chat uses one agent run until depth, attempts, or a Chaos budget is configured. Outside chat, depth applies when KAOS_CHAOS is on. A `kaos rebis run` invocation may override it for that one run with `--depth`.",

        example: "KAOS_CHAOS_DEPTH = adaptive",
    },
    ConfigDoc {
        key: "KAOS_CHAOS_BUDGET",
        summary: "What one chaos turn may spend, in model calls",
        details: "A ceiling, in model calls, on what a single turn is allowed to cost. When set it CHOOSES the shape: Kaos emits each candidate depth as Rebis source, prices it with the language's own cost checker, and runs the richest one whose provable floor fits. That makes it stronger than KAOS_CHAOS_DEPTH and it wins where both are set, because a budget says what the turn is worth while a depth only names machinery. At two attempts the floors are 2 for escalate, 3 for panel and 7 for full, so a budget of 2 runs escalate and a budget of 7 runs full. A budget smaller than the cheapest shape still runs the cheapest shape rather than refusing: answering as cheaply as possible beats not answering. The two generative depths are never chosen, because what a `><` writes is not known until it has written it and a ceiling honoured with an unreadable number is not honoured. Unset means no ceiling and KAOS_CHAOS_DEPTH decides.",
        kind: ValueKind::Integer,
        example: "KAOS_CHAOS_BUDGET = 3",
    },
    ConfigDoc {
        key: "KAOS_CHAOS_ATTEMPTS",
        kind: ValueKind::Integer,
        summary: "How many independent attempts chaos mode's panel depth runs before a judge picks one.",
        details: "Two by default — chosen over the old default of three because on hardware with one accelerator, attempts do not overlap in wall-clock time regardless of how independent they are, and two- or three-way disagreement resolves about equally often. `1` skips the judge entirely: a single lead, no arbitration, the cheapest turn `panel`/`full` depth can produce. Ignored entirely at `adaptive` depth, which fires no pre-run attempts. A value that is empty or does not parse as a positive integer falls back to the default. A `kaos rebis run` invocation may override it for that one run with `--attempts`.",
        example: "KAOS_CHAOS_ATTEMPTS = 2",
    },
    ConfigDoc {
        key: "KAOS_MODEL",
        kind: ValueKind::Text,
        summary: "Provider and model binding for model calls.",
        details: "Use `sim` for offline behavior or a provider:model form such as `ollama:qwen3:4b`, `openai:gpt-4o`, `openrouter:provider/model`, `claude:sonnet`, or `codex:sol` (the ChatGPT subscription through the `codex` CLI; `codex:terra`, `codex:luna`, and `codex:astra` are its siblings). The binding is shared by chat, agents, conclaves, and Rebis prompts. It may also name a chaos ROLE — `chaos:expert`, `chaos:fast`, or `chaos:cheap` (or `chaos:thinking`) — making this binding the mind that role names, on every surface that reads a model, until the role's own setting says otherwise.",
        example: "KAOS_MODEL = ollama:qwen3:4b",
    },
    ConfigDoc {
        key: "KAOS_THINK",
        kind: ValueKind::Choice,
        summary: "How hard reasoning models are asked to think before answering.",
        details: "Accepts `off`, `on`, `low`, `medium`, `high`, or `max`, and the boolean spellings this setting has always taken \u{2014} `true` reads as `on` and sends exactly the value it always sent, so an existing config file is unaffected. `on` asks for the model's own default effort; a named level asks Ollama for that effort specifically. The level matters because reasoning and answering share ONE token budget: Ollama reports a single `eval_count` for the pair and `num_predict` caps them together, so there is no percentage to divide between them and the only way to leave more room for the answer is to ask for less deliberation. A model that fills its window with a monologue and never answers is thinking too hard for the space it has, not short of permission to continue \u{2014} Kaos retries such a reply down the ladder (`low`, then `off`) before reporting a failure. A level is only put on the wire when one is named, so a server too old to know the level vocabulary is unaffected unless you ask for one. It applies to chats, agents, conclaves, and Rebis runs; a run may override it with `--think` or `--no-think`.",
        example: "KAOS_THINK = low",
    },
    ConfigDoc {
        key: "KAOS_AGENT_THINK",
        kind: ValueKind::Choice,
        summary: "Reasoning level for the tool-agent loop, when it should differ from KAOS_THINK.",
        details: "A tool-agent turn makes many model calls, so its deliberation level is the strongest cost lever there is; it is also a correctness lever, since deeper thinking solves more hard tasks. By default an agent turn follows `KAOS_THINK`. Set this to `off` or `low` to make turns faster at the cost of solving fewer hard tasks, or to `high`/`max` to push deeper. It affects only the multi-call agent loop; chat, Rebis nodes and other model calls keep `KAOS_THINK`.",
        example: "KAOS_AGENT_THINK = low",
    },
    ConfigDoc {
        key: "KAOS_TIMEOUT_S",
        kind: ValueKind::DurationSeconds,
        summary: "Timeout for one-shot completion calls.",
        details: "Sets the HTTP or subprocess wall timeout for direct completions such as `/cast`. It is not a total budget for a multi-step coding session.",
        example: "KAOS_TIMEOUT_S = 180",
    },
    ConfigDoc {
        key: "KAOS_CHAT_TIMEOUT_S",
        kind: ValueKind::DurationSeconds,
        summary: "Timeout for one chat or coding-agent model turn.",
        details: "Seconds for ONE chat turn. Left empty it falls back to KAOS_TIMEOUT_S, sitting on a 180-second floor if that is lower — the same ladder for the `/chat` front end and every server-side mind (god workers, the manager, the hint oracle, delivery dispatch), so a host configured for slower completions does not silently requeue its background turns. Set a value to pin it. Because generation is not streamed, a turn that times out loses everything it had produced.",
        example: "KAOS_CHAT_TIMEOUT_S = 900",
    },
    ConfigDoc {
        key: "KAOS_ABRAXAS_TIMEOUT_S",
        kind: ValueKind::DurationSeconds,
        summary: "Timeout for one Abraxas turn.",
        details: "Seconds for one Abraxas model call, not a whole scheduled run. Empty falls back to KAOS_CHAT_TIMEOUT_S, then 900. Default Abraxas turns grow their total time allowance as work continues. An explicit schedule --timeout sets a separate hard deadline for that run.",
        example: "KAOS_ABRAXAS_TIMEOUT_S = 1800",
    },
    ConfigDoc {
        key: "KAOS_ABRAXAS_STEPS",
        kind: ValueKind::Integer,
        summary: "Starting step budget for a turn Abraxas works itself.",
        details: "Abraxas does the work itself by default — reading, editing, running and testing like any agent — and delegates to beings when asked, when the request is about the Pleroma's beings, or when it judges a being more accurate; told to do it itself, it never delegates. This is the step budget such a working turn starts with (default 200); it grows while the work keeps advancing. Delegating turns keep their small fixed budget.",
        example: "KAOS_ABRAXAS_STEPS = 300",
    },
    ConfigDoc {
        key: "KAOS_ABRAXAS_WORK_TIMEOUT_S",
        kind: ValueKind::DurationSeconds,
        summary: "Wall-clock allowance for a turn Abraxas works itself.",
        details: "The whole turn's time allowance when Abraxas does the work itself (default 7200 seconds). KAOS_ABRAXAS_TIMEOUT_S still bounds each single model call.",
        example: "KAOS_ABRAXAS_WORK_TIMEOUT_S = 10800",
    },
    ConfigDoc {
        key: "KAOS_ABRAXAS_ATTEMPTS",
        kind: ValueKind::Integer,
        summary: "How many times Abraxas may rewrite a refused ritual.",
        details: "Each attempt is one model call, and every attempt after the first is shown its own ritual and the planner's exact refusal. A refused ritual changes NOTHING \u{2014} the planner is the authority and applies all-or-nothing \u{2014} so the only thing a low ceiling protects is the bill, while the thing it costs is a person told \u{201c}it could not\u{201d} about a ritual that was one argument from planning. Default 6, and no setting raises it past 12.",
        example: "KAOS_ABRAXAS_ATTEMPTS = 8",
    },
    ConfigDoc {
        key: "KAOS_MODEL_CONTEXT_TOKENS",
        kind: ValueKind::Integer,
        summary: "Context-window override for the selected model.",
        details: "Empty uses cached provider metadata when available, otherwise a conservative 16384-token fallback. Metadata refresh runs off the response path. Conversation and working-history budgets reserve room for instructions, tools, the current request and the reply. Set this for a host that does not report its window; switching models recalculates the allocation.",
        example: "KAOS_MODEL_CONTEXT_TOKENS = 32768",
    },
    ConfigDoc {
        key: "KAOS_CHAT_WINDOW_BYTES",
        kind: ValueKind::Integer,
        summary: "History ceiling for providers without prefix caching.",
        details: "Default 16384 UTF-8 bytes, further reduced by the model window and current request. Recent turns, a symbolic digest and query-relevant excerpts share the allocation. Applies to chats, Abraxas and runtime-delivered Rebis input. The current chat request and authored instructions remain exact. Full sources stay in their host archive; no compression model call is made. Positive overrides can lower the model allocation.",
        example: "KAOS_CHAT_WINDOW_BYTES = 16384",
    },
    ConfigDoc {
        key: "KAOS_CHAT_ANCHOR_BYTES",
        kind: ValueKind::Integer,
        summary: "History ceiling for cache-capable providers.",
        details: "Default 32768 UTF-8 bytes, further bounded by the selected model and current request. Half is reserved for question-relevant excerpts outside the stable cache prefix. The remainder carries recent history, a symbolic digest and recall metadata. Epochs advance in batches. Shared by ordinary chats, Abraxas and Rebis input projection; full originals remain retained. Positive overrides can lower the model allocation.",
        example: "KAOS_CHAT_ANCHOR_BYTES = 32768",
    },
    ConfigDoc {
        key: "KAOS_AGENT_CONTEXT_BYTES",
        kind: ValueKind::Integer,
        summary: "Byte budget for tool history in a Kaos agent turn.",
        details: "At most 65536 by default, reduced for the selected model after reserving the request and reply. This setting can lower that ceiling. Completed tool exchanges are compacted together when the window fills, retaining recent evidence and short receipts of older work. Large arguments and results are bounded as well. Task, system text, user corrections, and framing are outside this working-history budget. Complete traces remain retained. This applies to Kaos tool loops, not external CLI agents.",
        example: "KAOS_AGENT_CONTEXT_BYTES = 32768",
    },
    ConfigDoc {
        key: "KAOS_AGENT_NO_FOLD",
        kind: ValueKind::Boolean,
        summary: "Keep older tool results expanded until the working window fills.",
        details: "Off by default. Kaos uses local Rebis excerpts to reduce repeated input on long turns. Enable to disable early folding for workflows that frequently compare several large outputs. Normal context limits, log compression and exact evidence recall still apply.",
        example: "KAOS_AGENT_NO_FOLD = 1",
    },
    ConfigDoc {
        key: "KAOS_VISUAL_MEMORY",
        kind: ValueKind::Choice,
        summary: "Reuse derived visual observations of retained images.",
        details: "Default auto. The first eligible image encounter retains the original and sends its pixels without an extraction call. A later encounter requests one bounded OCR/visual description from the selected provider and can use its ASCII dictionary immediately. A model-requested recall restores originals within the same deadline. off or original bypasses observation and projection. This is lossy visual memory and extraction incurs model usage; text compression remains local. No Rebis syntax changes.",
        example: "KAOS_VISUAL_MEMORY = auto",
    },
    ConfigDoc {
        key: "KAOS_VISUAL_MEMORY_BYTES",
        kind: ValueKind::Integer,
        summary: "Total byte ceiling for substituted visual dictionaries.",
        details: "Default 8192, further bounded by the selected model's history allocation. Complete escaped observations must fit; otherwise original pixels stay attached. Bytes do not guarantee provider token cost. At most 16 images up to 32 MiB each are considered per request.",
        example: "KAOS_VISUAL_MEMORY_BYTES = 8192",
    },
    ConfigDoc {
        key: "KAOS_VISUAL_MEMORY_DIR",
        kind: ValueKind::Text,
        summary: "Retained originals and reusable visual observations.",
        details: "Empty uses the session store's visual-memory directory. Originals are addressed by SHA-256 over media type and bytes; observations are isolated by model, endpoint and schema version. Storage is local and originals are not automatically evicted. Deleting the directory clears visual memory; future attached images rebuild it. No remote image URL is fetched by compression.",
        example: "KAOS_VISUAL_MEMORY_DIR =",
    },
    ConfigDoc {
        key: "KAOS_AGENT_TURN_TOKENS",
        kind: ValueKind::Integer,
        summary: "Most tokens one agent turn may spend, prompt and output together.",
        details: "Empty uses 1000000 for ordinary agents and an initial, automatically growing allowance for Abraxas. A positive value pins the limit for both; `0` removes the bound. The third stop on a turn, and the only one that measures what a turn is actually billed for. `KAOS_MAX_STEPS` counts actions and `KAOS_AGENT_TURN_BUDGET_S` counts seconds, and neither is the cost: every step re-sends the whole working transcript, so the bill climbs with the SQUARE of the step count while both of those climb with the step count itself. Measured on one chat turn \u{2014} 98 steps, comfortably inside a 600-step budget and a four-hour clock the entire time, 4,350,114 prompt tokens against 16,290 written, and no answer at the end of it; its first twenty steps were 6% of that bill. It counts BILLED tokens: prompt minus what the provider served from its own cache, plus output \u{2014} so a well-cached conversation is not charged for the caching that makes it cheap. It applies only to minds that bill, never to local ollama, where there is no cost to cap. Reaching it does NOT end the turn: the mind is told this is its last turn and asked to answer now, and whatever it says is the result. Only twice the ceiling, reached after it was asked to finish and did not, ends a turn outright \u{2014} and even then the turn hands back the last words it wrote, never the bound's name. The wall clock works the same way.",
        example: "KAOS_AGENT_TURN_TOKENS = 2000000",
    },
    ConfigDoc {
        key: "KAOS_AGENT_TURN_BUDGET_S",
        kind: ValueKind::Integer,
        summary: "Seconds one agent turn may run before it is asked to finish.",
        details: "Unset, a turn's clock is derived: its step allowance times its own per-step estimate, capped at four hours. Pinning this wins outright and uncapped, because a number written by hand is a decision. It is the second of the three stops on a turn \u{2014} `KAOS_MAX_STEPS` counts actions, this counts seconds, `KAOS_AGENT_TURN_TOKENS` counts the bill \u{2014} and it exists because neither of the others can see a wedge: one turn was found 7h02m in on 3s of CPU, still inside its ninth step, with every individual deadline honoured. Checked BETWEEN steps, never inside an action, so nothing is ever cut half-done. Reaching it does not end the turn: the mind is told this is its last turn and asked to answer now, and what it writes is the result. It buys one model call and never another step, so a spent clock still cannot pay for more work. Only a mind that reaches for tools after being asked to finish ends the turn outright, and even then whatever it had written is handed back.",
        example: "KAOS_AGENT_TURN_BUDGET_S = 1800",
    },
    ConfigDoc {
        key: "KAOS_COMMAND_BUDGET",
        kind: ValueKind::Integer,
        summary: "Shell commands one deciding turn may run to look.",
        details: "The per-turn command budget behind the conductor's bash allowance: how many shell commands one deciding turn may run to look before it must answer or delegate the rest. Unset, 0, and not-a-number all use the default (12), and a value past the built-in ceiling (64) sits at the ceiling. Measured before the bound: 1,364 bash calls against 2 rebis proposals over 127 working turns, most of them upward reviews re-verifying a God's report line by line — so the default is generous rather than minimal, and an ordinary six-command investigation turn no longer runs dry. Control commands (bash_exempt) never spend it.",
        example: "KAOS_COMMAND_BUDGET = 12",
    },
    ConfigDoc {
        key: "KAOS_PROGRESS_MODEL",
        kind: ValueKind::Boolean,
        summary: "Use additional model calls to write progress summaries.",
        details: "Off by default: progress reuses the narration already generated with each action, adding no model calls. Enable only when separate model-written summaries justify their token cost and latency.",
        example: "KAOS_PROGRESS_MODEL = 0",
    },
    ConfigDoc {
        key: "KAOS_PROGRESS_EVERY_S",
        kind: ValueKind::DurationSeconds,
        summary: "Seconds between chat progress messages.",
        details: "Default 25; 0 disables periodic updates. Visual chats and Abraxas post an opening update, then visible messages outside tool folds with the latest reported activity and elapsed time. Updates report model calls and tool activity; quiet intervals do not repeat messages. Updates remain in the work trace and never become the final answer or a new request. KAOS_PROGRESS_MODEL enables optional extra model-written summaries of fresh activity; otherwise visual updates reuse existing narration without model calls. The terminal uses its existing model-written progress paragraphs.",
        example: "KAOS_PROGRESS_EVERY_S = 30",
    },
    ConfigDoc {
        key: "KAOS_THEURGY_MODEL",
        kind: ValueKind::Text,
        summary: "The model a mystery that thinks asks, when it is enacted.",
        details: "A Pleroma mystery that uses theurgy \u{2014} (ask …), (judge …), (consensus …), (writ …), (staffed …) \u{2014} fires a real model while it is enacted (`kaos pleroma enact`, or Abraxas): its `%` gates branch on the model's verdicts and its answers become what rites are given. This is the model those calls go to, unless a `/` in the mystery routes a call elsewhere. Empty uses KAOS_MODEL. Planning such a mystery is refused rather than spent: it is enacted, then cast like any other plan.",
        example: "KAOS_THEURGY_MODEL = openrouter:google/gemini-2.5-flash",
    },
    ConfigDoc {
        key: "KAOS_GENESIS_THINK_EVERY_S",
        kind: ValueKind::DurationSeconds,
        summary: "How often a universe's genesis may think on its own.",
        details: "A genesis that only reads the Pleroma is evaluated every two minutes and costs nothing. One that thinks \u{2014} (judge \u{2026}) whether the universe needs another God, (writ \u{2026}) what it should do \u{2014} fires the theurgy model each time it is enacted, so it is enacted at most once per this many seconds, shared by every window and host holding the universe. The moment is claimed before the model is asked, so a failing model is not retried every tick. 0 means a thinking genesis never runs on its own; empty uses the default of 3600 (an hour).",
        example: "KAOS_GENESIS_THINK_EVERY_S = 900",
    },
    ConfigDoc {
        key: "KAOS_MIC_ALLOWED",
        kind: ValueKind::Boolean,
        summary: "Whether Kaos may use the microphone.",
        details: "Asked the first time the top bar's microphone is pressed, in a window that says what is recorded and where it goes, and kept here. Empty means not asked yet; 0 means no, and pressing the microphone asks again. The microphone is the app's own \u{2014} ALSA on Linux, Audio Queue on macOS, opened at run time \u{2014} and records 16 kHz mono.",
        example: "KAOS_MIC_ALLOWED = 1",
    },
    ConfigDoc {
        key: "KAOS_WAKE",
        kind: ValueKind::Boolean,
        summary: "The \u{201c}Hey Abraxas\u{201d} voice command.",
        details: "On, the microphone listens all the time for \u{201c}Hey Abraxas\u{201d}, recognised on this machine against the three takes of it said when the command was turned on (kept beside this file as wake.json); idle audio is not transcribed or sent anywhere until it is heard. While a response is active, speech also goes to KAOS_STT_MODEL to recognize the standalone stop command, which interrupts generation and spoken playback without creating another agent turn. During playback, other speech is ignored. When woken, Abraxas sounds a short chime and says \u{201c}Hey, what's up?\u{201d} before listening for the command. Then what is said until a pause goes to Abraxas, and the conversation stays open \u{2014} follow-ups need no wake phrase while Abraxas answers and for thirty seconds after \u{2014} until \u{201c}that's all\u{201d}, \u{201c}goodbye\u{201d} or \u{201c}stop listening\u{201d}. Mute stops the listener while it is checked. Turning the command on without takes asks for them.",
        example: "KAOS_WAKE = 1",
    },
    ConfigDoc {
        key: "KAOS_STT_MODEL",
        kind: ValueKind::Choice,
        summary: "Who turns what the microphone hears into words.",
        details: "`free`: on this machine, no key and no cost \u{2014} CMU PocketSphinx, the system's speech recogniser, opened at run time (English, and less accurate than the hosted models). `openrouter:<model>`: an audio-capable OpenRouter model, sent the recording as an `input_audio` part. `openai:<model>`: OpenAI's transcription endpoint (`whisper-1`, `gpt-4o-mini-transcribe`). `auto` uses OpenRouter's Gemini Flash with an OpenRouter key, else `whisper-1` with an OpenAI key, else `free`.",
        example: "KAOS_STT_MODEL = free",
    },
    ConfigDoc {
        key: "KAOS_TTS_MODEL",
        kind: ValueKind::Choice,
        summary: "The voice Abraxas answers spoken questions with.",
        details: "`free`: espeak-ng, the system's speech synthesiser, opened at run time \u{2014} no key, no cost, nothing leaves the machine. `openai:<model>`: OpenAI's speech endpoint (`tts-1`, `gpt-4o-mini-tts`), a far more natural voice, with an OpenAI key. `off`: answers are never spoken. Only answers to something said to the microphone are read aloud, with pictures, tables and code mentioned rather than spelled out; the mute tickbox beside the microphone silences them without turning speech off.",
        example: "KAOS_TTS_MODEL = free",
    },
    ConfigDoc {
        key: "KAOS_VOICE_MUTE",
        kind: ValueKind::Boolean,
        summary: "Mute spoken answers: the microphone still listens.",
        details: "The tickbox beside the top bar's microphone. On, what you say still reaches Abraxas, and its answers are only shown, never read aloud.",
        example: "KAOS_VOICE_MUTE = 1",
    },
    ConfigDoc {
        key: "KAOS_PRETTY",
        kind: ValueKind::Boolean,
        summary: "Pretty mode: chats set as a page, with drawn charts and diagrams.",
        details: "On, every chat in the visual app \u{2014} Abraxas on Home, the Chat tab, God and Multiverse conversations \u{2014} sets answers as a page: ranked headings, nested and task lists, tables, note/warning callouts, code on its own plane, and pictures drawn from fenced blocks (```chart bar or line, ```progress, ```tree, ```flow). Off, answers are shown with the plain renderer. The \u{201c}Pretty mode\u{201d} tickbox beside each chat's message box writes this key, for all of them at once.",
        example: "KAOS_PRETTY = 1",
    },
    ConfigDoc {
        key: "KAOS_SEQUENTIAL",
        kind: ValueKind::Boolean,
        summary: "Run model calls to an Ollama server one at a time.",
        details: "For a machine with one local inference server. A Multiverse runs many minds at once \u{2014} every Archon, Power and Angel, Abraxas, the background hosts \u{2014} and against one Ollama server their calls interleave, evict each other's cache and time out while they wait. On, every call to an Ollama server first takes that server's turn, a lock file under the process registry held by the operating system for the length of that one request, so calls queue across every Kaos process and a process that dies lets go of its turn. Servers are told apart by address, so two machines still run side by side. Time spent waiting in line is not counted against a call's own timeout. Hosted providers are never queued. The Multiverse's global \u{201c}All multiverses: one model call at a time\u{201d} tickbox (and saving this key in Settings) switches it live everywhere. Each multiverse row also has its own persistent check; effective sequencing is GLOBAL OR LOCAL, so the global check always wins even when that multiverse's check is off. Both switch files are read as each call asks for its turn, so turning either applicable switch on makes the next call wait for those already in flight and turning both off releases calls waiting in line.",
        example: "KAOS_SEQUENTIAL = 1",
    },
    ConfigDoc {
        key: "KAOS_DISPATCH_SEQUENTIAL",
        kind: ValueKind::Boolean,
        summary: "Run exactly one dispatched Multiverse turn at a time.",
        details: "Default on. Distinct from KAOS_SEQUENTIAL, which queues Ollama model calls: this bounds the whole dispatched turn so one being runs at a time across every God and universe, the queue drains in priority order, and no second turn starts until the active one settles. Urgent person messages still preempt the queue but never overlap another lane. Set 0 to open parallel mode for measured, independent file domains.",
        example: "KAOS_DISPATCH_SEQUENTIAL = 0",
    },
    ConfigDoc {
        key: "KAOS_MAX_RETRIES",
        kind: ValueKind::Integer,
        summary: "Maximum automatic retries after a transient provider failure.",
        details: "Retries timeouts, rate limits, transient 5xx responses, and transport failures for chat turns, agent steps, and Rebis prompts, waiting 0.25, 0.25, 0.5, 0.75, 1.25, ... seconds (capped at 5) between attempts. The default is two retries after the first attempt; set a positive number to raise or lower the cap. Invalid requests, authentication errors, refusals, and explicit user cancellation are never retried.",
        example: "KAOS_MAX_RETRIES = 2",
    },
    ConfigDoc {
        key: "KAOS_MAX_TOKENS",
        kind: ValueKind::Integer,
        summary: "Maximum response-token budget for hosted providers.",
        details: "Sent as `max_tokens` to hosted providers \u{2014} the OpenAI-compatible APIs and the Anthropic API alike \u{2014} and clamped to whatever the chosen model actually allows, which the Anthropic Models API publishes per model. It is a guard against a runaway generation, not a budget to spend down, and it is deliberately NOT the model's maximum: Kaos sends `stream: false`, so on a non-streaming request this ceiling is also how long the connection may sit with nothing arriving. A generation allowed to run to a model's full 128K would buffer past the read timeout and be thrown away after you had paid for all of it. Raise it only alongside a longer timeout. A reasoning model can spend thousands of tokens thinking before it writes anything, so a low value truncates ordinary answers. Read from the environment first, then from this file. Local Ollama generation is not bounded by this \u{2014} it has no token cap unless `KAOS_NUM_PREDICT` sets one, and what limits a long reply there is the context window.",
        example: "KAOS_MAX_TOKENS = 32768",
    },
    ConfigDoc {
        key: "KAOS_NUM_PREDICT",
        kind: ValueKind::Integer,
        summary: "Optional Ollama generation-token cap.",
        details: "Empty means NO cap, which is the right default \u{2014} Ollama imposes none of its own, and what bounds a long reply is the context window rather than permission to keep going. Set it only to stop a small model that loops from burning the whole timeout, and set it high: a cap below what an answer needs cuts generation mid-token, and the reply then ends mid-sentence with no closing tag for the harness to parse. A tool call cut this way is dropped entirely. Kaos now appends a CUT OFF line when this happens rather than presenting the fragment as a finished answer. The window is the model's own maximum unless `KAOS_NUM_CTX` pins one. This key does not configure hosted providers, which use `KAOS_MAX_TOKENS`.",
        example: "KAOS_NUM_PREDICT = 4096",
    },
    ConfigDoc {
        key: "KAOS_NUM_CTX",
        kind: ValueKind::Integer,
        summary: "Optional Ollama context window, in tokens.",
        details: "Empty is the right setting for almost everyone. Kaos then asks the server what the model's own maximum window is and requests that \u{2014} one value per model, which is what keeps a session off the reload path, since a server reloads whenever the requested window differs from the loaded one. Measured: the same prompt cost 4.7s at the loaded size and 59.5s when a different one was asked for, 54.6s of that a reload. It is also the only setting that never silently truncates \u{2014} a server default is small (Ollama's is 4096) and an oversized prompt is not refused, its front is dropped. Set this only to pin a smaller window on a machine that cannot hold the full one; note that shrinking it does not free device memory for weights, it only gives you less context.",
        example: "KAOS_NUM_CTX = 32768",
    },
    ConfigDoc {
        key: "KAOS_OLLAMA_KEEP_ALIVE",
        kind: ValueKind::Text,
        summary: "How long an idle Ollama model stays resident, and cached.",
        details: "Sent verbatim as `keep_alive` on every Ollama request \u{2014} a duration string (`30m`), a plain number of seconds, or `-1` to hold the model until Ollama itself restarts. Empty leaves Ollama's own default, five minutes. The reason to raise it: Ollama already reuses a loaded model's prompt-processing state across calls that share a prefix (measured — a repeated ~100-token prefix processed roughly 3× faster than a fresh prompt of the same length, and the speedup held under concurrent requests too), but only while the model stays resident. A run whose calls are more than five minutes apart — waiting on a person, a slow tool, a long `[]` branch — pays a full reload AND loses that cache the moment the gap crosses the default. This does not change `KAOS_NUM_CTX`'s own reload rule: keeping the model resident longer is free, asking for a different window is not.",
        example: "KAOS_OLLAMA_KEEP_ALIVE = 30m",
    },
    ConfigDoc {
        key: "KAOS_FABLE_FALLBACK_MODEL",
        kind: ValueKind::Text,
        summary: "Optional fallback for a refused Claude Fable request.",
        details: "Empty disables fallback. Set a Claude model tag such as `claude-opus-5` when the Fable route should retry a refusal with another model.",
        example: "KAOS_FABLE_FALLBACK_MODEL = claude-opus-5",
    },
    ConfigDoc {
        key: "KAOS_PROVIDER_SORT",
        kind: ValueKind::Text,
        summary: "OpenRouter provider preference ordering.",
        details: "Optional OpenRouter routing policy. Common values are `throughput`, `latency`, and `price`; empty leaves provider selection to OpenRouter.",
        example: "KAOS_PROVIDER_SORT = throughput",
    },
    ConfigDoc {
        key: "KAOS_PROVIDER_ONLY",
        kind: ValueKind::Text,
        summary: "OpenRouter provider allow-list.",
        details: "Optional comma-separated provider slugs. When set, OpenRouter is told to use only those providers and not fall back to another provider.",
        example: "KAOS_PROVIDER_ONLY = together,novita",
    },
    ConfigDoc {
        key: "KAOS_ROUTE_ALLOW",
        kind: ValueKind::Text,
        summary: "Models a run may route ITSELF to.",
        details: "Optional comma-separated model prefixes. A Rebis program can choose its own model with `(/ ,name …)`, and a program that can pick its own backend can pick an expensive one nobody agreed to. When set, only selectors starting with one of these prefixes are permitted; empty leaves it unrestricted. A selector written in the source is never checked — a person already chose it.",
        example: "KAOS_ROUTE_ALLOW = ollama:",
    },
    ConfigDoc {
        key: "OPENAI_BASE_URL",
        kind: ValueKind::Url,
        summary: "OpenAI-compatible API base URL.",
        details: "Changes the host used by the OpenAI provider while retaining the `/v1/chat/completions` path. Credentials still come from `OPENAI_API_KEY` or `kaos auth`.",
        example: "OPENAI_BASE_URL = https://api.example.test",
    },
    ConfigDoc {
        key: "OPENROUTER_BASE_URL",
        kind: ValueKind::Url,
        summary: "OpenRouter API base URL.",
        details: "Overrides the OpenRouter host root. The provider appends its versioned catalog and chat paths; credentials still come from `OPENROUTER_API_KEY` or `kaos auth`.",
        example: "OPENROUTER_BASE_URL = https://openrouter.ai/api",
    },
    ConfigDoc {
        key: "KAOS_LOCAL_MODEL",
        kind: ValueKind::Text,
        summary: "Model served by a local OpenAI-compatible endpoint.",
        details: "Inactive unless both KAOS_LOCAL_MODEL and KAOS_LOCAL_URL are set. When both are set, ordinary model resolution uses this local binding through the same OpenAI-compatible route as a hosted OpenAI model, overriding KAOS_MODEL; no OPENAI_API_KEY is needed (KAOS_LOCAL_API_KEY is optional, otherwise a placeholder bearer is sent). An explicit provider selector in a program still wins for that call.",
        example: "KAOS_LOCAL_MODEL = qwen3-coder",
    },
    ConfigDoc {
        key: "KAOS_LOCAL_URL",
        kind: ValueKind::Text,
        summary: "Base URL of a local OpenAI-compatible model server.",
        details: "The host root, e.g. http://127.0.0.1:8080 or http://127.0.0.1:11434/v1; /v1/chat/completions is appended by the route. Read with KAOS_LOCAL_MODEL to activate the local binding; absent either setting leaves the binding inactive.",
        example: "KAOS_LOCAL_URL = http://127.0.0.1:8080",
    },
    ConfigDoc {
        key: "OLLAMA_HOST",
        kind: ValueKind::Url,
        summary: "Ollama server URL.",
        details: "Points local model calls at another Ollama server. A bare `host:port` is accepted and receives an `http://` scheme automatically.",
        example: "OLLAMA_HOST = http://127.0.0.1:11434",
    },
    ConfigDoc {
        key: "KAOS_MAX_STEPS",
        kind: ValueKind::Integer,
        summary: "Maximum tool/action loop steps in a coding agent.",
        details: "Ceiling on tool calls one agent may make, when the agent does not raise it. The agent can: a `budget` action asks for more steps and names what is left to do, bounded by a hard 200. That is the intended path — a limit set from outside knows what was ASKED, and only the agent, having looked, knows what remains. Left empty it is estimated from the instruction it was given — roughly a step per 400 characters, held between 14 and 200 — because a flat number cannot serve both “rename this variable” and “check every file in this repository parses and repair what does not”, which spends a dozen reads before it changes anything. A run that stops here reports “step limit reached without a failure”, which is a stop rather than a result. Set a value to pin it; an explicit number always wins. What bounds a genuinely runaway agent is the turn timeout, which also scales.",
        example: "KAOS_MAX_STEPS = 24",
    },
    ConfigDoc {
        key: "KAOS_HAND",
        kind: ValueKind::TriState,
        summary: "Use native provider tool calling when available.",
        details: "Empty, `auto` or `1` uses native tool calling for OpenRouter, OpenAI and Ollama, where it was measured to finish multi-file repairs that the parsed action protocol never reached. `0` forces Kaos's parsed action protocol. Claude CLI has its own tools.",
        example: "KAOS_HAND = true",
    },
    ConfigDoc {
        key: "KAOS_PROTECT",
        kind: ValueKind::Text,
        summary: "Comma-separated path fragments protected from edits.",
        details: "Reads remain allowed, but file-tool writes and edits whose paths contain a listed fragment are refused. Shell commands can still bypass this guard, so it is a mutation ward rather than a sandbox.",
        example: "KAOS_PROTECT = tests,fixtures/locked",
    },
    ConfigDoc {
        key: "KAOS_NO_FORGE",
        kind: ValueKind::Boolean,
        summary: "Disable automatic reproduction-script forging.",
        details: "With `1`, a coding run without an explicit validation gate skips the Forge phase that tries to create `kaos_repro.py` before solving the task.",
        example: "KAOS_NO_FORGE = true",
    },
    ConfigDoc {
        key: "KAOS_NO_DREAM",
        kind: ValueKind::Boolean,
        summary: "Disable the between-attempt Dream phase.",
        details: "With `1`, failed coding attempts do not make the short toolless hypothesis call used to seed the next spiral attempt.",
        example: "KAOS_NO_DREAM = false",
    },
    ConfigDoc {
        key: "KAOS_NO_PARADIGM",
        kind: ValueKind::Boolean,
        summary: "Disable paradigm rotation between coding attempts.",
        details: "With `1`, retries do not receive the prompts that force a different debugging hypothesis. The first attempt remains unchanged.",
        example: "KAOS_NO_PARADIGM = false",
    },
    ConfigDoc {
        key: "KAOS_ALLOW_TOOLS",
        kind: ValueKind::Boolean,
        summary: "Let agents use file and command tools without asking.",
        details: "With `1`, a launched agent may edit files and run shell commands as part of a task. Empty or `0` keeps the default Ask stance, where tool use waits for approval. On the command line this is the `--allow-tools` flag, exported to the child as this variable.",
        example: "KAOS_ALLOW_TOOLS = true",
    },
    ConfigDoc {
        key: "KAOS_MYTH",
        kind: ValueKind::Expression,
        summary: "Rebis orchestration expression used by `/conclave`.",
        details: "The expression is parsed by Kaos's myth language. `${KAOS_K}` is expanded while the config loads, so the default spread width follows the quorum setting. Override it to compose a different gather, vote, spread, or agentic flow.",
        example: "KAOS_MYTH = (= task (&) ([vote] ($ task) ($ task) ($ task) ($ task) ($ task)))",
    },
    ConfigDoc {
        key: "KAOS_K",
        kind: ValueKind::Integer,
        summary: "Default number of conclave leaves.",
        details: "The width `kaos conclave` uses when it composes a myth for itself, and the width an old-syntax `KAOS_MYTH` writing `${KAOS_K}` expands to. It does NOT drive `KAOS_MYTH`\u{2019}s shipped default any more: a Rebis program writes its branches out, so the number of firings is read off the page instead of resolved from a setting.",
        example: "KAOS_K = 5",
    },
    ConfigDoc {
        key: "KAOS_AGENTIC",
        kind: ValueKind::Boolean,
        summary: "Make conclave leaves full tool-using agents.",
        details: "With `1`, each myth leaf gets an isolated working copy and can read, edit, and run commands before its result is voted on. With `0`, leaves are ordinary model completions.",
        example: "KAOS_AGENTIC = true",
    },
    ConfigDoc {
        key: "KAOS_ARENA",
        kind: ValueKind::Text,
        summary: "Working tree used by agentic conclave leaves.",
        details: "Sets the root copied for each agentic leaf. The default `.` means the current directory of the `/conclave` process; file-tool writes are isolated before a winning diff is selected.",
        example: "KAOS_ARENA = /home/facu/code/project",
    },
    ConfigDoc {
        key: "KAOS_MAX_CONCURRENCY",
        kind: ValueKind::Integer,
        summary: "Maximum concurrent agentic conclave leaves.",
        details: "Bounds the semaphore shared by agentic myth sessions. Values below one are normalized to one. This is separate from `KAOS_REBIS_MAX_CONCURRENCY`, which bounds Rebis square branches.",
        example: "KAOS_MAX_CONCURRENCY = 2",
    },
    ConfigDoc {
        key: "KAOS_ALLOW_SUDO",
        kind: ValueKind::Boolean,
        summary: "Let an agent's shell actions ask for elevation.",
        details: "Off by default: a command naming sudo, doas, su or pkexec is refused with a reason rather than run. This is a guardrail against accident and NOT a containment boundary — quoting and substitution can hide the word, and a model that means to escalate and can write arbitrary shell is not stopped by a string search. What it buys is the case that actually happens: an agent reaching for `sudo apt-get` because a tool was missing, on a machine where nobody agreed to that. Note that agent shell actions run with stdin closed, so even when permitted only passwordless sudo can succeed; an interactive prompt fails for want of a tty.",
        example: "KAOS_ALLOW_SUDO = 1",
    },
    ConfigDoc {
        key: "KAOS_FULL_MACHINE_ACCESS",
        kind: ValueKind::Boolean,
        summary: "Give every Kaos agent access to the whole machine.",
        details: "Off by default. With `1`, Abraxas, Gods, workers and coding agents may read and edit absolute paths outside their starting workspace, run commands without a provider sandbox, and use passwordless elevation. The visual Full machine access checkbox changes this live for existing hosts. This is a trust switch, not a sandbox setting.",
        example: "KAOS_FULL_MACHINE_ACCESS = 0",
    },
    ConfigDoc {
        key: "KAOS_LOAD_ROOTS",
        kind: ValueKind::Text,
        summary: "Extra directories `(&: …)` may read, beyond the run's own.",
        details: "A Rebis program reads files through `(&: path)`, and the path is confined to the directory the run started in — a program people share could otherwise name `../../.ssh/id_rsa` and have a host open it. This names additional directories, `:`-separated, and says which trust is being extended and to what. Reach for it before `KAOS_LOAD_ANYWHERE`. Read from the environment and this file only: a program cannot widen its own access.",
        example: "KAOS_LOAD_ROOTS = /Users/me/data:/Users/me/code/other-repo",
    },
    ConfigDoc {
        key: "KAOS_LOAD_ANYWHERE",
        kind: ValueKind::Boolean,
        summary: "Remove the path limit on `(&: …)` entirely.",
        details: "Whatever the person running it can read, the program can read. Honest about what it is, and named so nobody sets it without meaning to — prefer `KAOS_LOAD_ROOTS`, which states the trust rather than removing the question. Only the person running a program can set this; the program cannot.",
        example: "KAOS_LOAD_ANYWHERE = 1",
    },
    ConfigDoc {
        key: "KAOS_MAX_AGENT_STEPS",
        kind: ValueKind::Integer,
        summary: "Optional ceiling on steps an agent may reach by asking.",
        details: "The `budget` action lets an agent raise its own step limit because only the agent, having looked, knows how much work remains. Empty means no built-in ceiling; set a number only when you deliberately want a hard cap.",
        example: "KAOS_MAX_AGENT_STEPS = 400",
    },
    ConfigDoc {
        key: "KAOS_MAX_BASH_TIMEOUT_S",
        kind: ValueKind::DurationSeconds,
        summary: "Optional ceiling on a model-named shell timeout.",
        details: "An agent names `timeout_s` per command, since it knows whether it wrote `ls` or an hour of backtesting. That number is a judgement, not a permission: past this ceiling a command is hung rather than slow. Default one hour.",
        example: "KAOS_MAX_BASH_TIMEOUT_S = 7200",
    },
    ConfigDoc {
        key: "KAOS_BASH_TIMEOUT_S",
        kind: ValueKind::DurationSeconds,
        summary: "Per-shell-action timeout for agentic leaves.",
        details: "Default seconds an agentic `bash` action may run. The agent overrides it per command with `timeout_s`, bounded by a hard hour — it knows whether it just wrote `ls` or a backtest over fifty symbols, and one number cannot serve both. Each action is killed after the effective value. A full validation gate has its own wider `KAOS_GATE_TIMEOUT_S` cap.",
        example: "KAOS_BASH_TIMEOUT_S = 900",
    },
    ConfigDoc {
        key: "KAOS_GATE",
        kind: ValueKind::Text,
        summary: "Verifier run by a Rebis `[check]` mediator.",
        details: "The shell command a `([check] A B \u{2026})` square runs over each branch answer, keeping the first it exits zero for. The candidate arrives on `$CANDIDATE` and on stdin, so a `grep` and a `python3 verify.py` both work. The PROGRAM cannot name a command \u{2014} a mediator head is one atom \u{2014} so this is the only place a gate is chosen, and a run without `--allow-tools` refuses `[check]` rather than answering unverified. Empty means no gate is configured.",
        example: "KAOS_GATE = cargo test --quiet",
    },
    ConfigDoc {
        key: "KAOS_GATE_TIMEOUT_S",
        kind: ValueKind::DurationSeconds,
        summary: "Validation-gate wall timeout.",
        details: "Bounds one test or verification command used to weigh an agentic attempt. It is intentionally independent of the per-command shell cap because a gate may run an entire suite.",
        example: "KAOS_GATE_TIMEOUT_S = 1200",
    },
    ConfigDoc {
        key: "KAOS_QUIET",
        kind: ValueKind::Boolean,
        summary: "Suppress live agentic conclave progress.",
        details: "With `1`, leaf and gate status is not printed while the myth runs. It does not suppress the final verdict or diagnostics.",
        example: "KAOS_QUIET = true",
    },
    ConfigDoc {
        key: "KAOS_SEARCH",
        kind: ValueKind::Text,
        summary: "Which search service the web tools use.",
        details: "Names the provider an agent's `search` tool goes through: `duckduckgo` (the default, needs no key), `serper`, or `tavily`. The keyed providers read their credential from the same store as the model providers, so `serper` and `tavily` can be set with the credential commands. An unrecognised name is refused rather than silently replaced by the default.",
        example: "KAOS_SEARCH = duckduckgo",
    },
    ConfigDoc {
        key: "KAOS_SEARCH_RESULTS",
        kind: ValueKind::Integer,
        summary: "How many search results an agent is shown.",
        details: "A search returns a ranked list, and only the top of it is usually worth the prompt space. Fewer results is a cheaper turn and a more decisive agent; more is worth it when the first few are consistently wrong. `0` means no limit \u{2014} whatever the provider returned. Providers cap themselves too, so asking for more than they send changes nothing.",
        example: "KAOS_SEARCH_RESULTS = 8",
    },
    ConfigDoc {
        key: "KAOS_SEARCH_SNIPPETS",
        kind: ValueKind::Boolean,
        summary: "Show each result's summary line, not just its title and link.",
        details: "On, a result carries the provider's own summary, which is often enough to decide whether the page is worth fetching. Off, results are title and URL only \u{2014} several times smaller in the prompt, at the cost of an agent that has to fetch a page to learn what it is about.",
        example: "KAOS_SEARCH_SNIPPETS = true",
    },
    ConfigDoc {
        key: "KAOS_SEARCH_SNIPPET_CHARS",
        kind: ValueKind::Integer,
        summary: "How much of each result's summary to keep.",
        details: "Provider summaries vary from a phrase to a paragraph, and a page of them crowds out the conversation. Cut at this many characters. `0` keeps them whole. Ignored when `KAOS_SEARCH_SNIPPETS` is off.",
        example: "KAOS_SEARCH_SNIPPET_CHARS = 200",
    },
    ConfigDoc {
        key: "KAOS_UNIT",
        kind: ValueKind::Integer,
        summary: "Twin-ladder charge per transcript step.",
        details: "Character budget granted by one Fibonacci rung for callers of the legacy charge library. Familiar and Conductor use KAOS_AGENT_CONTEXT_BYTES instead.",
        example: "KAOS_UNIT = 1000",
    },
    ConfigDoc {
        key: "KAOS_BASE",
        kind: ValueKind::Integer,
        summary: "Twin-ladder middle charge floor.",
        details: "Middle character floor for callers of the legacy twin-ladder charge library. This does not size Familiar or Conductor model transcripts.",
        example: "KAOS_BASE = 700",
    },
    ConfigDoc {
        key: "KAOS_RUNGS",
        kind: ValueKind::Integer,
        summary: "Number of meaningful twin-ladder rungs.",
        details: "Reach of the legacy charge library's Fibonacci curve from the first intent and newest observation. Familiar and Conductor use shared symbolic context budgets instead.",
        example: "KAOS_RUNGS = 7",
    },
    ConfigDoc {
        key: "KAOS_REBIS_MAX_EXPANSIONS",
        kind: ValueKind::Integer,
        summary: "Maximum structural macro expansions per Rebis run.",
        details: "Counts calls to Rebis macros, including recursive expansion. Left EMPTY the host chooses, which is what you want: the language ships a small default sized for an embedder that must not be surprised, and a hosted run is not that \u{2014} it can afford a large budget because Kaos owns the recovery (`KAOS_REBIS_RESTART` starts the next process and the prompt journal replays what completed). This file used to write `256` here, which meant the host default could never apply and every long-running program had to discover the number and override it. `0` disables macro expansion rather than making it unlimited.",
        example: "KAOS_REBIS_MAX_EXPANSIONS = 512",
    },
    ConfigDoc {
        key: "KAOS_REBIS_MAX_MODULES",
        kind: ValueKind::Integer,
        summary: "Maximum distinct imported Rebis modules per run.",
        details: "Counts uncached module loads through `(# name)`. `0` disables imports; already-resolved definitions are not repeatedly charged as new module loads.",
        example: "KAOS_REBIS_MAX_MODULES = 128",
    },
    ConfigDoc {
        key: "KAOS_REBIS_MAX_CONTEXT_VISITS",
        kind: ValueKind::Integer,
        summary: "Maximum work per context selection or numeric observation.",
        details: "Bounds query bytes, indexed matches and node visits shared by all nested selectors in one ?< ... > operation, or by one numeric context observation and its operand. Exhaustion returns a diagnostic, never a partial selection. 0 disables these operations. This is independent of model-call budgets and applies to runs and chat harnesses.",
        example: "KAOS_REBIS_MAX_CONTEXT_VISITS = 8388608",
    },
    ConfigDoc {
        key: "KAOS_REBIS_MAX_CALLS",
        kind: ValueKind::Integer,
        summary: "Maximum model calls per Rebis process.",
        details: "Counts model-backed prompts across the whole orchestration, including branches and nested structures. `0` makes execution model-silent; it does not mean unlimited. Hosted TUI runs use this as a renewable slice.",
        example: "KAOS_REBIS_MAX_CALLS = 2048",
    },
    ConfigDoc {
        key: "KAOS_REBIS_MAX_CONCURRENCY",
        kind: ValueKind::Integer,
        summary: "Maximum parallel Rebis square branches.",
        details: "Only parallel orchestration uses this bound; sequential execution remains in program order. `1` and `0` both mean sequential, while nested squares each obey the same per-square bound.",
        example: "KAOS_REBIS_MAX_CONCURRENCY = 8",
    },
    ConfigDoc {
        key: "KAOS_REBIS_GIT_WORKTREES",
        kind: ValueKind::Boolean,
        summary: "Isolate live tool-using square branches with Git worktrees.",
        details: "Opt-in. With `1`, each concurrent `[]` child receives a detached worktree and Kaos reconciles its Git-visible edits in source order before the mediator runs. If Git, worktree support, or a repository is unavailable, Kaos explains how to enable the dependency and continues sequentially instead of failing the run.",
        example: "KAOS_REBIS_GIT_WORKTREES = true",
    },
    ConfigDoc {
        key: "KAOS_REBIS_SHARED_PARALLEL",
        kind: ValueKind::Boolean,
        summary: "Run live tool-using square branches concurrently in one shared working tree.",
        details: "Opt-in, and meant to be set by a program that coordinates its own writes \u{2014} usually in its config.rebis. Without it (or KAOS_REBIS_GIT_WORKTREES), a run with --allow-tools executes every `[]` sequentially, because concurrent agents writing one tree can race. Set it when each branch writes only to its own directory and shared files are append-only under a lock: worktree isolation would instead copy the whole tree per branch and merge back with the later child winning overlapping hunks, which loses rows from shared ledgers. Bounded by KAOS_REBIS_MAX_CONCURRENCY; KAOS_REBIS_GIT_WORKTREES takes precedence when both are on.",
        example: "KAOS_REBIS_SHARED_PARALLEL = 1",
    },
    ConfigDoc {
        key: "KAOS_REBIS_RESTART",
        kind: ValueKind::Boolean,
        summary: "Restart a Rebis program when its process ends.",
        details: "A Rebis program has no I/O and cannot relaunch itself, and the expansion budget is finite by design \u{2014} so a loop written never to end still stops, and something outside it has to start the next one. With this set, `kaos rebis run` re-executes itself in place when the run finishes: the prompt journal replays what was already answered, so the next process continues from the cut rather than from the beginning. A run that ends in under `KAOS_REBIS_RESTART_MIN_S` seconds did no work, and enough of those in a row stops the loop rather than spinning \u{2014} that is the difference between a supervisor and a hot loop. Set it in a program's own `settings.env` so the program is self-sufficient.",
        example: "KAOS_REBIS_RESTART = 1",
    },
    ConfigDoc {
        key: "KAOS_REBIS_MAX_RECOVERIES",
        kind: ValueKind::Integer,
        summary: "Consecutive fruitless restarts before the supervisor stops.",
        details: "How many times `KAOS_REBIS_RESTART` may relaunch a run that ended having done no work, before it stops and leaves the last failure on screen. Twelve rungs of the Fibonacci wait is roughly one and three quarter hours, which covers a server reboot or a network outage and does not cover a program that cannot succeed. This bound was described by the supervisor from the beginning and not enforced: a run was found at recovery attempt 47 after twelve hours, re-sending a full turn at a shared model on every rung while every newly started run queued behind it. Raise it when a genuine outage is longer than the default window.",
        example: "KAOS_REBIS_MAX_RECOVERIES = 12",
    },
    ConfigDoc {
        key: "KAOS_REBIS_TIMEOUT_S",
        kind: ValueKind::DurationSeconds,
        summary: "Timeout for one model-backed Rebis turn.",
        details: "Seconds for ONE Rebis model turn. Left empty it is estimated from the work the turn actually has: the size of the prompt, and the stance \u{2014} thinking multiplies it (a reasoning model deliberates before it writes), tool authority multiplies it again (each call folds its output into the next prompt, so one turn is several), and chaos mode multiplies it once more (a program is composed first, then run). They compound, and the result starts from a 3-minute floor. The arithmetic assumes roughly 4 characters per token and about 22 generated tokens per second, doubled for margin. Set a value to pin the budget instead \u{2014} an explicit number always wins, and is the right choice when your hardware is far from that rate or you want a hard ceiling. Because generation is not streamed, a turn that times out loses everything it had produced.",
        example: "KAOS_REBIS_TIMEOUT_S =",
    },
    ConfigDoc {
        key: "KAOS_REBIS_KNOWLEDGE",
        kind: ValueKind::Boolean,
        summary: "Add the full Rebis reference to a chat's system prompt.",
        details: "Off by default: a chat already has its own Rebis knowledge, and attaching README, docs, and the systems and category papers consumes context on every turn. On, it is added to the system prompt with an explicit `REBIS_KNOWLEDGE_BYTES=` boundary, the same way a chat's history and question are already delimited \u{2014} inspectable data, not a silently widened prompt. The reference comes from the `rebis-lang` crate this build links, which compiles it in, so there is no path to configure and the text is pinned to that build; rebuild Kaos after updating the bundled documents. It covers symbolic types, the pure categorical kernel, effectful contracts and strict offline import checking. The visual chat pane's own per-conversation toggle overrides this default for that conversation either way, so turning this on here is a global default rather than the only way to reach it.",
        example: "KAOS_REBIS_KNOWLEDGE = 1",
    },
    ConfigDoc {
        key: "KAOS_DEBUG",
        kind: ValueKind::Boolean,
        summary: "Enable diagnostic logging in shared components.",
        details: "With `1`, selected provider, conductor, and familiar paths emit extra diagnostics. It does not turn on model authority or change runtime limits.",
        example: "KAOS_DEBUG = true",
    },
];

/// Return the documentation for one persistent setting.
pub fn documentation(key: &str) -> Option<&'static ConfigDoc> {
    CONFIG_DOCS.iter().find(|doc| doc.key == key)
}

/// The closed set of values a [`ValueKind::Choice`] setting accepts, in the
/// order an interface should offer them. Empty for every other kind.
///
/// A function rather than a field on [`ConfigDoc`], so adding a choice list
/// touches one place instead of every one of the fifty-odd literals above. It is
/// what lets a settings interface render a picker generically, rather than
/// growing a branch per key — which is how `theme` was handled, and how the
/// second such setting would have been.
pub fn choices(key: &str) -> &'static [&'static str] {
    match key {
        "theme" => &["dark", "light"],
        // The thinking ladder. Only the canonical spellings are offered; the
        // boolean forms still READ (see `crate::think::Think::parse`) so an
        // existing file keeps working, but a picker should not teach them.
        "KAOS_THINK" => &["off", "on", "low", "medium", "high", "max"],
        // The agent loop's own ladder, same spellings as `KAOS_THINK`: every
        // level `Think::parse` names must be offered, because an unknown one
        // reads back as `off` and a picker that taught only some of them would
        // silently turn thinking off for a level it never showed.
        "KAOS_AGENT_THINK" => &["off", "on", "low", "medium", "high", "max"],
        "KAOS_CHAOS_DEPTH" => &["escalate", "panel", "full", "adaptive", "generative"],
        "KAOS_VISUAL_MEMORY" => &["auto", "off"],
        "KAOS_STT_MODEL" => &[
            "auto",
            "free",
            "openrouter:google/gemini-2.5-flash",
            "openai:whisper-1",
            "openai:gpt-4o-mini-transcribe",
        ],
        "KAOS_TTS_MODEL" => &["free", "openai:tts-1", "openai:gpt-4o-mini-tts", "off"],
        _ => &[],
    }
}

/// How hard reasoning models should think, read the way every setting is read:
/// environment first, then the file.
///
/// The one correct reader for `KAOS_THINK`. It was a boolean, and the boolean
/// reader is still in this file and still answers `false` for `"high"` — so a
/// call site left on [`enabled`] would silently turn a configured level OFF.
/// That is the whole reason this exists as a named function rather than a
/// `Think::parse` sprinkled at each site.
pub fn think() -> crate::think::Think {
    let raw = std::env::var("KAOS_THINK")
        .ok()
        .or_else(|| read_value("KAOS_THINK"));
    raw.as_deref().map_or(crate::think::Think::Off, |value| {
        crate::think::Think::parse(value)
    })
}

/// The reasoning level a tool-agent turn uses.
///
/// By default this is the operator's own [`think`] level: deliberation depth is
/// a correctness lever as much as a cost one. Measured on the set2 tasks, a
/// global `KAOS_THINK = max` cut to `low` ran a bug-fix turn ~9x faster and
/// turned most turns wrong — the deeper level was buying the solves. So the
/// default respects what the operator chose.
///
/// `KAOS_AGENT_THINK` is the opt-in knob for a machine that would rather be
/// fast: set it to `off` or `low` for quicker turns that may solve fewer hard
/// tasks, or `high`/`max` to push the other way. It affects only the
/// multi-call agent loop; chat, Rebis nodes and everything else keep the global
/// [`think`] level.
pub fn agent_think() -> crate::think::Think {
    let named = std::env::var("KAOS_AGENT_THINK")
        .ok()
        .or_else(|| read_value("KAOS_AGENT_THINK"));
    resolve_agent_think(named.as_deref(), think())
}

/// The pure decision behind [`agent_think`], split out so it can be tested
/// without mutating the process environment (which other tests read).
fn resolve_agent_think(named: Option<&str>, global: crate::think::Think) -> crate::think::Think {
    use crate::think::Think;
    named
        .and_then(|value| {
            let value = value.trim();
            Think::from_label(value).or_else(|| Some(Think::parse(value)))
        })
        .unwrap_or(global)
}

/// The complete file written when no config exists. Every key has a nearby
/// explanation so the file remains useful when edited from a terminal. Empty
/// values are meaningful defaults: they leave an optional override disabled.
/// `${KAOS_K}` is expanded while loading, so changing the quorum also changes
/// the default myth.
pub const DEFAULT_CONFIG: &str = r#"# Kaos configuration
# Uppercase shell environment variables override this file. Provider API keys
# belong in ~/.config/kaos/credentials; use visual Settings or `kaos auth`.

# Optional locations; empty uses automatic discovery.
REBIS_COLLECTION_PATH =
KAOS_BIN =

# Rebis editor palette. `theme` accepts dark or light.
theme = dark
# Use Vim-style bindings in newly opened Rebis editors.
vim_mode = false

# The chaos stance. Off, an agent is handed an intent and works it. On, the
# intent is written as a Rebis program first and the program is what runs, so
# its cost can be read before it is paid. Applies to chats, Rebis runs, and
# sigil stacks; every child process inherits it. On by default: composing
# first is the stance this project settled on, not a special case a host
# opts into. Unbound chaos:expert/fast/cheap roles resolve to KAOS_MODEL, not
# Claude, so this can't silently start routing calls to a different provider.
KAOS_CHAOS = true

# Fetch the Rebis module collection (fmzbl/rebis-collection) into
# ~/.kaos/rebis-collection when nothing else provides it. REBIS_COLLECTION_PATH,
# a project's own modules/, and a sibling checkout all win over the fetch.
KAOS_COLLECTION_FETCH = true

# Full auto. Off, work that fails pauses and waits for you. On, authority is
# granted up front and a failed step is retried from its checkpoint, backing off
# along the Fibonacci sequence up to the budget below. It never answers an `&`
# port and never retries a refused gate.
KAOS_AUTO = false
KAOS_AUTO_ATTEMPTS = 6

# The three minds a chaos program names by role instead of by provider, so the
# same program runs on a subscription here and on a local model there without
# being edited. `(/ chaos:expert "...")` asks for the hard mind, `chaos:fast`
# for the quick one, `chaos:cheap` (or `chaos:thinking`) for the cheap one that
# still deliberates. Empty means the built-in default for that role: KAOS_MODEL
# itself, or sim when KAOS_MODEL names a role. A role is a model variable too —
# `KAOS_MODEL = chaos:expert` binds everything to the hard mind.
KAOS_CHAOS_EXPERT =
KAOS_CHAOS_FAST =
KAOS_CHAOS_CHEAP =

# How much of chaos mode's own machinery a turn runs. `escalate` (the default)
# is one attempt, a triage of it, and a panel only on a turn the triage
# doubts; `panel` runs the attempts and a judge on every turn; `full` adds a
# brief, a verification and a gate; `adaptive` and `generative` write their own
# shape. And how many independent attempts a panel runs before a judge picks
# one — two by default, `1` skips the judge entirely.
KAOS_CHAOS_DEPTH =
KAOS_CHAOS_ATTEMPTS =

# What one chaos turn may spend, in model calls. Setting this CHOOSES the
# shape: each candidate depth is emitted as Rebis source, priced by the
# language's own cost checker, and the richest one whose provable floor fits
# is what runs. It therefore overrides KAOS_CHAOS_DEPTH — a budget says what a
# turn is worth, a depth only names machinery. At two attempts the floors are
# 2 for escalate, 3 for panel, 7 for full. Empty means no ceiling.
KAOS_CHAOS_BUDGET =

# Mind and provider selection. `sim` is offline; use provider:model for a live
# backend, for example `ollama:qwen3:4b` or `openrouter:provider/model`.
KAOS_MODEL = sim
# How hard reasoning-capable models think before answering: off, on, low,
# medium, high, or max. Reasoning and the answer share one token budget, so a
# lower level is what leaves more room for the answer. `true` still reads as
# `on`.
KAOS_THINK = off
# Seconds for one-shot completions such as `/cast`, not a whole agent run.
KAOS_TIMEOUT_S = 600
# Seconds for one model turn inside a tool-using chat or coding agent.
KAOS_CHAT_TIMEOUT_S =
# Seconds for one Abraxas turn: reading the framework, deciding the shape of a
# system and writing the ritual. Empty falls back to the chat turn, then 900.
KAOS_ABRAXAS_TIMEOUT_S =
# Abraxas works itself by default (an agent: reads, edits, runs, tests) and
# delegates to beings when asked or when it judges a being more accurate. Steps a
# working turn starts with (it grows while work advances), and its whole time.
KAOS_ABRAXAS_STEPS =
KAOS_ABRAXAS_WORK_TIMEOUT_S =
# How many times Abraxas may rewrite a ritual the planner refused. A refusal
# changes nothing, and each rewrite is shown exactly what was wrong.
KAOS_ABRAXAS_ATTEMPTS = 6
# Optional actual context size for a host that does not advertise it.
KAOS_MODEL_CONTEXT_TOKENS =
# History ceilings, reduced for the model. Shared symbolic excerpts preserve
# relevant older context; originals stay searchable. No summarization call.
KAOS_CHAT_WINDOW_BYTES = 16384
# Cache-capable providers reserve half for live, query-relevant excerpts.
KAOS_CHAT_ANCHOR_BYTES = 32768
# Working tool history, excluding the task and user corrections.
# Completed exchanges compact together; recent evidence remains stable.
KAOS_AGENT_CONTEXT_BYTES = 65536
# Keep older reads expanded until normal eviction instead of folding early.
KAOS_AGENT_NO_FOLD = 0
# Reasoning level for the multi-call tool-agent loop, when it should differ from
# KAOS_THINK. Empty follows KAOS_THINK. `off`/`low` make turns faster at the
# cost of solving fewer hard tasks; `high`/`max` pushes the other way.
KAOS_AGENT_THINK =
# Visual memory makes one bounded description/OCR call on a new image.
# Original pixels are retained; later calls reuse notes with pixel recall.
KAOS_VISUAL_MEMORY = auto
KAOS_VISUAL_MEMORY_BYTES = 8192
KAOS_VISUAL_MEMORY_DIR =
# Most BILLED tokens one agent turn may spend — prompt minus cache reads, plus
# output; 0 removes the bound. The step count and the wall clock both climb with
# the number of steps; the bill climbs with its square, because every step
# re-sends the transcript. This is the stop that measures that. Reaching it asks
# the turn to finish and take its answer, rather than ending it. Local models
# are never bounded by it: there is no bill to cap. Empty uses that default
# for ordinary agents and lets Abraxas grow its allowance as work continues.
# A positive value pins the limit for Abraxas too; 0 disables it entirely.
KAOS_AGENT_TURN_TOKENS =
# Seconds one agent turn may run before it is asked to finish; 0 derives it
# from the turn's own step allowance and per-step estimate, capped at four
# hours. A pinned value wins outright and uncapped. Like the bill above, it
# asks the turn for its answer rather than ending it, and it buys one model
# call to answer in — never another step.
KAOS_AGENT_TURN_BUDGET_S = 0
# Shell commands one deciding turn may run to look before it must answer or
# delegate the rest. Unset, 0, and not-a-number all use the default (12),
# and a value past the built-in ceiling (64) sits at the ceiling. Control
# commands (bash_exempt) never spend it.
KAOS_COMMAND_BUDGET =
# Extra model calls for progress summaries; off reuses existing narration.
KAOS_PROGRESS_MODEL = 0
# Seconds between progress paragraphs in a working chat; 0 turns them off.
KAOS_PROGRESS_EVERY_S = 25
# The model a mystery that thinks asks when enacted; empty uses KAOS_MODEL.
KAOS_THEURGY_MODEL =
# Seconds between a thinking genesis's own enactments; 0 = never.
KAOS_GENESIS_THINK_EVERY_S = 3600
# The microphone: asked on first use (empty = not asked yet).
KAOS_MIC_ALLOWED =
# 1 listens for "Hey Abraxas", recognised on this machine.
KAOS_WAKE = 0
# Who transcribes the microphone: auto, free (on this machine), or a model.
KAOS_STT_MODEL = auto
# The voice spoken answers use: free (on this machine), a model, or off.
KAOS_TTS_MODEL = free
# 1 keeps spoken answers silent; the microphone still listens.
KAOS_VOICE_MUTE = 0
# Chats set as a page, with charts and diagrams drawn from fenced blocks.
KAOS_PRETTY = 1
# 1 runs Ollama calls one at a time per server, for a single local server.
KAOS_SEQUENTIAL = 0
# One dispatched Multiverse turn at a time across all Gods; on by default.
KAOS_DISPATCH_SEQUENTIAL = 1
# Retry transient provider failures this many times after the first attempt.
# Four is the default cap, with Fibonacci backoff between tries.
KAOS_MAX_RETRIES = 4
# Maximum generated tokens for hosted providers (OpenAI-compatible and
# Anthropic). Ollama is bounded by its context window, not by this.
KAOS_MAX_TOKENS = 32768
# Optional Ollama `num_predict`; empty keeps Ollama's own default.
KAOS_NUM_PREDICT =
# Optional Ollama context window; empty fits the window to each prompt.
# Share of the model's own maximum context window to request, as a percent.
KAOS_NUM_CTX =
# How long an idle Ollama model stays resident and its prompt cache warm;
# empty keeps Ollama's own five-minute default.
KAOS_OLLAMA_KEEP_ALIVE =
# Optional Claude model used when the Fable route refuses a request.
KAOS_FABLE_FALLBACK_MODEL =
# Optional OpenRouter routing sort: throughput, latency, or price.
KAOS_PROVIDER_SORT =
# Optional comma-separated OpenRouter provider allow-list; no fallbacks.
KAOS_PROVIDER_ONLY =
# Model prefixes a run may route ITSELF to with `(/ ,name …)`; empty is
# unrestricted. Selectors written in the source are never checked.
KAOS_ROUTE_ALLOW =
# OpenAI-compatible, OpenRouter, and Ollama endpoint roots.
OPENAI_BASE_URL = https://api.openai.com
# Local OpenAI-compatible binding; inactive unless both model and URL are set.
KAOS_LOCAL_MODEL =
KAOS_LOCAL_URL =
OPENROUTER_BASE_URL = https://openrouter.ai/api
OLLAMA_HOST = http://127.0.0.1:11434

# Agent working. This is the maximum action count for one coding session.
KAOS_MAX_STEPS =
# Native HTTP tool calling: empty or 1 on, 0 forces the parsed protocol.
KAOS_HAND =
# Comma-separated path fragments whose file-tool writes are refused.
KAOS_PROTECT =
# Disable automatic reproduction-script forging.
KAOS_NO_FORGE = 0
# Disable the between-attempt hypothesis call.
KAOS_NO_DREAM = 0
# Disable paradigm rotation between retries.
KAOS_NO_PARADIGM = 0
# Let agents use file and command tools without asking (the `--allow-tools` flag).
KAOS_ALLOW_TOOLS = 0
# Conclave. `${KAOS_K}` follows the quorum below when expanded.
KAOS_K = 5
# The Rebis program `/conclave` runs. `(&)` obtains the task; the branches are
# written out, so the five firings this costs are countable by reading it.
KAOS_MYTH = (= task (&) ([vote] ($ task) ($ task) ($ task) ($ task) ($ task)))
# Make myth leaves full read/edit/bash agents instead of completions.
KAOS_AGENTIC = 0
# Root copied for agentic leaves.
KAOS_ARENA = .
# Maximum concurrent agentic leaves; values below one become one.
KAOS_MAX_CONCURRENCY = 3
# Per-shell-action and validation-gate wall limits, in seconds. An agent may
# name its own `timeout_s` per command up to the ceiling, and raise its own step
# budget with the `budget` action up to that ceiling — both are what the agent
# knows and a fixed number cannot.
KAOS_BASH_TIMEOUT_S = 600
KAOS_MAX_BASH_TIMEOUT_S =
KAOS_MAX_AGENT_STEPS =
# Directories a Rebis `(&: path)` may read, beyond the run's own. Empty means
# the run's directory alone; KAOS_LOAD_ANYWHERE removes the limit outright.
KAOS_LOAD_ROOTS =
KAOS_LOAD_ANYWHERE = 0
# Let an agent's shell actions ask for elevation. Off by default; a guardrail
# against accident rather than a containment boundary, and stdin is closed, so
# only passwordless sudo can work even when this is on.
KAOS_ALLOW_SUDO = 0
# Give Abraxas and every God/agent unrestricted filesystem and command access.
# This is machine-wide and intentionally separate from per-run sudo permission.
KAOS_FULL_MACHINE_ACCESS = 0
KAOS_GATE =
KAOS_GATE_TIMEOUT_S = 300
# Suppress live agentic progress, not the final verdict.
KAOS_QUIET = 0
# Which search service the agents' `search` tool goes through. The default needs
# no account; brave, serper and tavily read a key from the credential store.
KAOS_SEARCH = duckduckgo
# What a search hands back: how many results, whether each carries the
# provider's summary line, and how much of that summary to keep. 0 means no
# limit. Fewer, shorter results make a cheaper turn; more make a better-informed
# one.
KAOS_SEARCH_RESULTS = 8
KAOS_SEARCH_SNIPPETS = true
KAOS_SEARCH_SNIPPET_CHARS = 200

# Twin-ladder transcript compaction: per-rung charge, middle floor, and rung count.
KAOS_UNIT = 700
KAOS_BASE = 500
KAOS_RUNGS = 5

# Rebis runtime. Zero disables macro expansion, imports, or model calls; zero
# concurrency is sequential and zero timeout falls back to its safe default.
KAOS_REBIS_MAX_EXPANSIONS =
KAOS_REBIS_MAX_MODULES = 64
KAOS_REBIS_MAX_CONTEXT_VISITS = 8388608
KAOS_REBIS_MAX_CALLS = 1024
KAOS_REBIS_MAX_CONCURRENCY = 4
# Optional live tool-agent parallelism for `[]`. Requires Git + a repository;
# unavailable Git falls back to normal sequential execution.
KAOS_REBIS_GIT_WORKTREES = 0
# Live tool-agent parallelism in ONE shared tree, for programs that coordinate
# their own writes (own output dirs, locked append-only shared files). Usually
# set per program in its config.rebis rather than here.
KAOS_REBIS_SHARED_PARALLEL = 0
# Seconds for one Rebis model turn, not the complete recursive process.
KAOS_REBIS_TIMEOUT_S =
KAOS_REBIS_RESTART = 0
KAOS_REBIS_MAX_RECOVERIES = 12
# Add the full Rebis reference (README, docs/*.md, the systems paper) to a
# chat's system prompt. It comes from the rebis-lang crate this build links, so
# there is nothing to configure. Off by default: it is ~80K tokens on every
# turn, and a per-conversation toggle in the visual chat pane overrides this
# default for its own conversation either way.
KAOS_REBIS_KNOWLEDGE = 0

# Shared-component diagnostics: 1 on, 0 off.
KAOS_DEBUG = 0

# ── Environment only — NOT settings ──────────────────────────────────────────
#
# Kaos also reads the variables below, and none of them belong in this file.
# They are listed so that everything Kaos reads is visible in one place, and so
# a reader can tell a preference from a credential or a private flag.
#
# Credentials come from visual Settings, `kaos auth`, or a shell export. Writing one
# here would put it on disk in plain text, and Kaos will not read it from here.
# The rest are set by a parent process or the run transport, not by a person.
#
# The complete list with descriptions is in the visual Settings tab and in
# `docs/CONFIGURATION.md`; a test keeps all three in step with the source.
#
#   OPENAI_API_KEY  ANTHROPIC_API_KEY  OPENROUTER_API_KEY   — credentials
#   KAOS_SESSION  KAOS_RESUME  KAOS_FOLD                   — child process
#   KAOS_CHAT_OUTPUT  KAOS_CHAT_TRACE                         — child process
#   KAOS_STREAM  KAOS_STREAM_IDLE_S                         — hosted reply streaming
#   KAOS_STARTUP_TRACE                                     — native startup phase timing
#   KAOS_ABRAXAS_SCHEDULE_ID  KAOS_ABRAXAS_CONTEXT             — scheduled child
#   KAOS_RAW_CHAT_TASK_STDIN  KAOS_CONFORMANCE_MODEL        — child / harness
#   KAOS_PAUSE_ON_TRANSIENT  KAOS_RUN_PROCESS_GROUP         — run transport
#   KAOS_REBIS_CHECKPOINT  KAOS_REBIS_DIRECTIVE             — run transport
#   KAOS_REBIS_INLET  KAOS_REBIS_NEST                       — run transport
#   KAOS_RUN_SANDBOX                                        — the run's own dir
#   KAOS_PROGRAM_CONFIG                                     — which config.rebis a run uses
#   KAOS_RUN_GRAPH  KAOS_RUN_GRAPH_CONTINUE                 — a run's live graph file
#   KAOS_RUN_GRAPH_FIXTURE  KAOS_RUN_GRAPH_NEEDLE           — run-graph render test
#   KAOS_SELF_BIND_ROLE                                     — self-registration test child
#   KAOS_AGENT_INBOX  KAOS_INFERENCE_SCOPE                  — live turn / multiverse scope
#   KAOS_CONFIG_DOC                                        — test-only: documentation guard override
#   KAOS_LOCAL_API_KEY                                     — optional env-only bearer for the local model endpoint
#   KAOS_GOD_AGENT  KAOS_GOD_REQUEST_DIR  KAOS_GOD_TRACE_PATH — a God's turn
#   KAOS_HINTS  KAOS_HINT_MODEL                             — a worker's hint shots
#   KAOS_SESSION_DIR                                        — session store
#   KAOS_HISTORY_DIR                                        — visual chat input history
#   KAOS_VISUAL_BACKEND                                     — Linux native display backend
#   KAOS_DIAGNOSTICS_DIR                                    — crash and slow-frame logs
#   KAOS_HANDBOOK_ISOLATED  KAOS_HANDBOOK_SHOTS               — test-only: isolated handbook screenshots
#   KAOS_TEST_ABRAXAS_MODE                                  — test-only: detached worker fixture
#   KAOS_TEST_PINNED_WINDOW                                 — test-only: pinned context-window re-run guard
#   KAOS_SKY_SHOTS                                          — test-only: where shot tests write PNGs
#   KAOS_LAYOUT_SHOTS  KAOS_FEED_SHOTS  KAOS_LOOM_SHOT       — test-only: where layout tests write PNGs
#   KAOS_TIMESTAMP_AT                                       — test-only: fixed now for the timestamp tests
#   KAOS_LIVE_MODEL                                         — test-only: the model the live Abraxas test asks
#   KAOS_LIVE_AUTO                                          — test-only: 1 runs that test with Auto-accept on
#   KAOS_MEMDEX_STORES                                      — set by a host: memory stores an agent's recall resolves keys in
#   KAOS_MEMORY_FIRST                                       — default on: memdex answers unchanged read-only commands
#   KAOS_ABRAXAS_BACKGROUND                                 — set by the window: an Abraxas turn may outlive it
#   KAOS_ABRAXAS_AUTO_ACCEPT                                — set by the window: Abraxas's rites apply without asking
#   KAOS_APP_WINDOW                                         — pid of the window `kaos app` drives
#   KAOS_BENCH_TRACE  KAOS_MIC_OUT  KAOS_MIC_SECONDS  KAOS_STT_SAMPLE — test-only: benchmarks and voice tests
#   KAOS_TELEGRAM_BOT_TOKEN                                 — private bot credential
#   KAOS_TELEGRAM_ALLOWED_USERS                             — approved Telegram user IDs
#   KAOS_HOME                                               — the Kaos store
#   KAOS_DOMINION                                           — Environment-only. `0`, `off`, `false` or `no` stops beings on this machine casting mysteries: a Pleroma is only changed by the person, who asks Abraxas directly.
#   KAOS_HOST_TURN_BUDGET_S                                 — Environment-only. Host-wide wall-clock ceiling, in seconds, for any dispatched turn: the god pin wins, then KAOS_AGENT_TURN_BUDGET_S, then this, then 240.
#   KAOS_PLANE_IDLE_S                                       — Environment-only. Idle seconds after which a host may dissolve an imaginary plane; defaults to six hours. Raise it to keep a long-running plane alive between looks.
#   KAOS_TELEGRAM_API_URL                                   — Environment-only. Points the Telegram bot at a local Bot API server or test stub (https://, http://127.0.0.1 or http://localhost only); unset, api.telegram.org is used.
#   KAOS_TELEGRAM_E2E_BIN                                   — Test-only. Path of the `kaos` binary the ignored Telegram end-to-end tests run (required by them); unset, those tests do nothing.
#   KAOS_TELEGRAM_E2E_MODEL                                 — Test-only. Model the ignored Telegram end-to-end tests answer with; unset they use a cheap simulator, so no model is spent by default.
#   KAOS_TELEGRAM_E2E_REQUEST                               — Test-only. First message the ignored Telegram end-to-end tests send; defaults to "Hello from Telegram. What is in this multiverse?".
#   KAOS_TELEGRAM_SHOTS                                     — Test-only. Directory where the Telegram window tests write their headless PNG screenshots; unset, those tests do nothing.
#   KAOS_TELEGRAM_UPGRADED                                  — Set by the Telegram service during a self-upgrade, not by hand: the fresh binary reads and removes it, then publishes "Now running the new build" in the chat.
#   KAOS_BRIDGE_SCREENS                                     — Pins the bridge's monitors for a test or screenshot: overrides real display discovery with a monitor list, `WxH+X+Y` per monitor, comma-separated, in points, first listed primary. Unset, monitors are discovered from X11.
#   KAOS_AUDIT_MODEL                                        — live audit harness
"#;

/// `~/.config/kaos/config`, honouring `XDG_CONFIG_HOME`.
pub fn path() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("kaos/config")
}

/// The settings a program carries beside itself.
pub const PROGRAM_SETTINGS: &str = "settings.env";

/// Seed unset environment variables from a `settings.env` beside a program.
///
/// A Rebis program is not only its source. `rebis-money` needs an expansion
/// budget three orders of magnitude above the language default — its loop is
/// written never to end, and the default of 256 is about one round — so running
/// it correctly meant knowing to export a variable first. It said so in its
/// README, which is the wrong place for a precondition: a program that only
/// works when the person launching it remembers a second step does not work.
///
/// So a program may carry its settings in the directory it lives in, and they
/// are loaded when it runs. The file is the same `KEY = value` format as the
/// global config, and the same rule governs it: **an already-set variable is
/// never overwritten**. Precedence therefore reads outward from the caller —
/// explicit environment, then the program's own settings, then the global
/// config, then the built-in default. A person who exports something still
/// wins, and a program that says nothing about a key still gets the default.
///
/// Unlike [`load`] this creates nothing. A program with no settings file is the
/// ordinary case and must stay silent; writing a defaults file next to
/// someone's source because they ran it once would be a surprise, and in a
/// repository it would be a spurious diff.
///
/// Keys are not filtered against `CONFIG_KEYS`. The global config is a
/// documented surface with a known set; this is a program stating what IT
/// needs, which legitimately includes variables Kaos has never heard of —
/// `rebis-money` reads `REBIS_MONEY_COIN` and its Python does the same. A
/// filter here would silently drop exactly the settings the program cares most
/// about.
pub fn load_beside(program: &Path) -> io::Result<Option<PathBuf>> {
    let Some(directory) = program.parent() else {
        return Ok(None);
    };
    let path = directory.join(PROGRAM_SETTINGS);
    if !path.is_file() {
        return Ok(None);
    }
    let values = read_path(&path)?;
    for (key, value) in &values {
        // A key the global config seeded is not "already set" in the sense
        // this rule protects: the person did not export it, `load` copied it
        // from the file this one is meant to outrank. Treating it as explicit
        // inverted the documented precedence — a program's `settings.env`
        // asking for 64 concurrent branches silently got the global 4.
        if value.is_empty() || (std::env::var_os(key).is_some() && !seeded_from_file(key)) {
            continue;
        }
        std::env::set_var(key, expand(value, &values));
    }
    Ok(Some(path))
}

/// The run configuration a program carries: `config.rebis`.
///
/// `settings.env` answers "which variables does this program need", and it
/// yields to anything already in the environment. That is the wrong rule for
/// the question a person actually has when they leave a file next to a
/// program: "run it like THIS, wherever it is started from". Started from the
/// terminal, the global config has already been copied into the environment;
/// started from the visual desk's source tab, from the TUI buffer, or by a
/// restart or resume, the child inherits its host's whole environment. Either
/// way a yielding file loses to values nobody chose for this program — which is
/// exactly how a six-lane hunt asking for 64 branches ran on the global 4.
///
/// So `config.rebis` OUTRANKS everything except the flags typed on the
/// invocation itself. For one `kaos rebis run` the order is:
///
///   1. flags on this command line;
///   2. `config.rebis` (run options and variables);
///   3. the process environment (what the shell or host exported);
///   4. `settings.env` beside the program;
///   5. the global config;
///   6. the built-in default.
///
/// It is applied by the `kaos rebis run` child, which every host spawns, so the
/// terminal, the visual desk, the TUI, process restart and resume all honour it
/// without each re-implementing it.
///
/// The file is Rebis-shaped data, never executed: each top-level form is one
/// setting.
///
/// ```rebis
/// ; run options — the `kaos rebis run` flags, by their names
/// (allow-tools)                 ; bare = on; (auto false) = off
/// (auto)
/// (think max)                   ; --think=max
/// (checkpoint "log/run.checkpoint")   ; relative to this file
///
/// ; any UPPERCASE name is a Kaos config key or an environment variable
/// (KAOS_REBIS_MAX_CONCURRENCY 64)
/// (KAOS_MODEL "openrouter:z-ai/glm-5.3-flash")
/// (REBIS_MONEY_COIN btc)
/// (KAOS_REBIS_MAX_CALLS "")     ; empty = unset, back to the built-in default
/// ```
///
/// Discovery: the nearest `config.rebis` in the program's directory (or the
/// stated `--program-root`) or any directory above it. `--config=PATH` or
/// `KAOS_PROGRAM_CONFIG=PATH` names one explicitly; `--no-config` or
/// `KAOS_PROGRAM_CONFIG=off` ignores it.
pub const PROGRAM_CONFIG: &str = "config.rebis";

/// Names a `config.rebis` explicitly, or `off` to ignore discovery.
pub const PROGRAM_CONFIG_ENV: &str = "KAOS_PROGRAM_CONFIG";

/// The `kaos rebis run` options a `config.rebis` may set, with whether each
/// takes a value. Kept beside the parser so the two cannot drift: a name not
/// in here is a typo and is refused, never silently ignored.
pub const PROGRAM_CONFIG_OPTIONS: &[(&str, ProgramOption)] = &[
    ("allow-tools", ProgramOption::Switch),
    ("auto", ProgramOption::Switch),
    ("chaos", ProgramOption::Switch),
    ("chat", ProgramOption::Switch),
    ("dry", ProgramOption::Switch),
    ("sudo", ProgramOption::Switch),
    ("no-think", ProgramOption::Switch),
    ("think", ProgramOption::OptionalValue),
    ("checkpoint", ProgramOption::Path),
    ("program-root", ProgramOption::Path),
    ("attempts", ProgramOption::Value),
    ("depth", ProgramOption::Value),
];

/// How one run option in `config.rebis` is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgramOption {
    /// `(auto)` or `(auto true)` adds `--auto`; `(auto false)` adds nothing.
    Switch,
    /// `(think)` adds `--think`; `(think max)` adds `--think=max`.
    OptionalValue,
    /// `(attempts 3)` adds `--attempts=3`.
    Value,
    /// Like `Value`, with a relative path resolved against the file's directory.
    Path,
}

/// A parsed `config.rebis`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProgramConfig {
    /// The file it was read from.
    pub path: PathBuf,
    /// `kaos rebis run` flags, in file order, e.g. `--think=max`.
    pub flags: Vec<String>,
    /// Variables to set (`Some`) or unset (`None`), in file order.
    pub env: Vec<(String, Option<String>)>,
}

impl ProgramConfig {
    /// Read and parse one `config.rebis`.
    pub fn read(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let base = path.parent().unwrap_or_else(|| Path::new("."));
        let (flags, env) = parse_program_config(&text, base)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        Ok(Self {
            path: path.to_path_buf(),
            flags,
            env,
        })
    }

    /// Put the file's variables into this process's environment, OVERRIDING
    /// what is there (see [`PROGRAM_CONFIG`] for why this file outranks the
    /// environment). An empty value removes the variable, which returns that
    /// key to the built-in default.
    pub fn apply_env(&self) {
        for (key, value) in &self.env {
            match value {
                Some(value) => std::env::set_var(key, value),
                None => std::env::remove_var(key),
            }
        }
    }
}

/// Find the `config.rebis` for a program.
///
/// `explicit` is a `--config=` path; `start` is the program's root directory
/// (or its file). `KAOS_PROGRAM_CONFIG` is consulted when no flag named one:
/// `off`/`none`/`0` disables discovery, anything else is a path. Otherwise the
/// nearest `config.rebis` in `start` or an ancestor wins.
pub fn locate_program_config(explicit: Option<&Path>, start: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = explicit {
        return Some(path.to_path_buf());
    }
    if let Ok(named) = std::env::var(PROGRAM_CONFIG_ENV) {
        let named = named.trim();
        if matches!(
            named.to_ascii_lowercase().as_str(),
            "off" | "none" | "0" | "false"
        ) {
            return None;
        }
        if !named.is_empty() {
            return Some(PathBuf::from(named));
        }
    }
    let start = start?;
    let mut directory = if start.is_dir() {
        Some(start)
    } else {
        start.parent()
    };
    // `Path::new("main.rebis").parent()` is `""`, which names nothing on disk;
    // treat it as the current directory so a bare file name still finds its
    // config.
    let current = std::env::current_dir().ok();
    while let Some(dir) = directory {
        let dir = if dir.as_os_str().is_empty() {
            match &current {
                Some(current) => current.as_path(),
                None => break,
            }
        } else {
            dir
        };
        let candidate = dir.join(PROGRAM_CONFIG);
        if candidate.is_file() {
            return Some(candidate);
        }
        directory = dir.parent();
    }
    None
}

/// Whether a run of the program rooted at `root` will be configured by a
/// `config.rebis` (honouring `KAOS_PROGRAM_CONFIG`).
///
/// For HOSTS. The visual desk and the TUI add their own stance to every run
/// they start — `--think=`, `--auto`, `--chaos`, `--chat` — and the child cannot
/// tell those from flags a person typed, which outrank the file. So a host asks
/// this first and, for a configured program, leaves its stance out: the file is
/// how that program runs, from the source tab exactly as from the terminal.
/// `--allow-tools` is not stance: hosts that grant tools keep granting them.
pub fn governed_by_program_config(root: Option<&Path>) -> bool {
    locate_program_config(None, root).is_some()
}

/// Parse `config.rebis` text. `base` resolves relative paths.
///
/// A small reader of its own rather than the Rebis parser: the file is data, a
/// list of `(name value)` forms, and must never be expanded or executed —
/// reading it with the language would make a typo look like a macro call.
// Preserve the public return shape shared by hosts and configuration readers.
#[allow(clippy::type_complexity)]
pub fn parse_program_config(
    text: &str,
    base: &Path,
) -> Result<(Vec<String>, Vec<(String, Option<String>)>), String> {
    let forms = read_config_forms(text)?;
    let mut flags = Vec::new();
    let mut env = Vec::new();
    for (line, form) in forms {
        let (name, value) = match form.as_slice() {
            [name] => (name.clone(), None),
            [name, value] => (name.clone(), Some(value.clone())),
            _ => {
                return Err(format!(
                    "line {line}: a setting is `(name)` or `(name value)`, found {} items",
                    form.len()
                ))
            }
        };
        let ConfigToken::Atom(name) = name else {
            return Err(format!(
                "line {line}: a setting's name is a bare word, not a string"
            ));
        };
        let value = value.map(|value| match value {
            ConfigToken::Atom(text) | ConfigToken::Text(text) => text,
        });
        if name.bytes().any(|byte| byte.is_ascii_uppercase()) {
            if !name
                .bytes()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_')
            {
                return Err(format!(
                    "line {line}: `{name}` mixes cases; variables are UPPER_SNAKE_CASE and run options are lower-kebab-case"
                ));
            }
            let Some(value) = value else {
                return Err(format!(
                    "line {line}: `({name})` needs a value; write `({name} \"\")` to unset it"
                ));
            };
            env.push((name, (!value.is_empty()).then_some(value)));
            continue;
        }
        let Some((_, kind)) = PROGRAM_CONFIG_OPTIONS
            .iter()
            .find(|(known, _)| *known == name)
        else {
            let known: Vec<&str> = PROGRAM_CONFIG_OPTIONS
                .iter()
                .map(|(known, _)| *known)
                .collect();
            return Err(format!(
                "line {line}: unknown run option `{name}` (run options: {}; variables are UPPERCASE)",
                known.join(", ")
            ));
        };
        match (kind, value) {
            (ProgramOption::Switch, None) => flags.push(format!("--{name}")),
            (ProgramOption::Switch, Some(value)) => match value.to_ascii_lowercase().as_str() {
                "true" | "on" | "yes" | "1" => flags.push(format!("--{name}")),
                "false" | "off" | "no" | "0" => {}
                other => return Err(format!("line {line}: `{name}` is on or off, not `{other}`")),
            },
            (ProgramOption::OptionalValue, None) => flags.push(format!("--{name}")),
            (ProgramOption::OptionalValue | ProgramOption::Value, Some(value)) => {
                flags.push(format!("--{name}={value}"));
            }
            (ProgramOption::Value | ProgramOption::Path, None) => {
                return Err(format!("line {line}: `{name}` needs a value"))
            }
            (ProgramOption::Path, Some(value)) => {
                let path = Path::new(&value);
                let path = if path.is_absolute() {
                    path.to_path_buf()
                } else {
                    base.join(path)
                };
                flags.push(format!("--{name}={}", path.display()));
            }
        }
    }
    Ok((flags, env))
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ConfigToken {
    Atom(String),
    Text(String),
}

/// Split `config.rebis` into top-level `( … )` forms of tokens, each with the
/// line it starts on. `;` comments run to the end of a line, as in Rebis.
fn read_config_forms(text: &str) -> Result<Vec<(usize, Vec<ConfigToken>)>, String> {
    let mut forms = Vec::new();
    let mut chars = text.chars().peekable();
    let mut line = 1;
    let mut current: Option<(usize, Vec<ConfigToken>)> = None;
    while let Some(c) = chars.next() {
        match c {
            '\n' => line += 1,
            c if c.is_whitespace() => {}
            ';' => {
                while let Some(&next) = chars.peek() {
                    if next == '\n' {
                        break;
                    }
                    chars.next();
                }
            }
            '(' => {
                if current.is_some() {
                    return Err(format!("line {line}: settings do not nest"));
                }
                current = Some((line, Vec::new()));
            }
            ')' => match current.take() {
                Some(form) if form.1.is_empty() => {
                    return Err(format!("line {}: empty setting `()`", form.0))
                }
                Some(form) => forms.push(form),
                None => return Err(format!("line {line}: `)` without `(`")),
            },
            '"' => {
                let mut value = String::new();
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some('n') => value.push('\n'),
                            Some('t') => value.push('\t'),
                            Some(other) => value.push(other),
                            None => return Err(format!("line {line}: unfinished string")),
                        },
                        Some('\n') => {
                            line += 1;
                            value.push('\n');
                        }
                        Some(other) => value.push(other),
                        None => return Err(format!("line {line}: unfinished string")),
                    }
                }
                match current.as_mut() {
                    Some((_, tokens)) => tokens.push(ConfigToken::Text(value)),
                    None => return Err(format!("line {line}: a value outside `( … )`")),
                }
            }
            c => {
                let mut atom = String::from(c);
                while let Some(&next) = chars.peek() {
                    if next.is_whitespace() || matches!(next, '(' | ')' | ';' | '"') {
                        break;
                    }
                    atom.push(next);
                    chars.next();
                }
                match current.as_mut() {
                    Some((_, tokens)) => tokens.push(ConfigToken::Atom(atom)),
                    None => return Err(format!("line {line}: `{atom}` outside `( … )`")),
                }
            }
        }
    }
    if let Some((start, _)) = current {
        return Err(format!("line {start}: `(` is never closed"));
    }
    Ok(forms)
}

/// Create the complete defaults file if absent, then seed unset environment
/// variables from it. An existing file is read exactly as the user left it.
pub fn load() -> io::Result<PathBuf> {
    let path = path();
    ensure_config(&path)?;
    let values = read_path(&path)?;
    for key in CONFIG_KEYS.iter().copied().filter(|key| {
        key.starts_with("KAOS_")
            || matches!(
                *key,
                "OPENAI_BASE_URL" | "OPENROUTER_BASE_URL" | "OLLAMA_HOST" | "REBIS_COLLECTION_PATH"
            )
    }) {
        if seeded_from_file(key) {
            reseed(key, values.get(key).map_or("", String::as_str));
            continue;
        }
        let Some(value) = values.get(key).filter(|value| !value.is_empty()) else {
            continue;
        };
        if std::env::var_os(key).is_none() {
            std::env::set_var(key, expand(value, &values));
            seeded()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(key.to_string());
        }
    }
    Ok(path)
}

/// The keys [`load`] copied from the file into this process's environment.
///
/// Remembered so that a later [`set_value`] can move them too. Without it a
/// setting changed in the window — `OLLAMA_HOST` pointed at another machine —
/// was written to the file and then ignored until restart, because every
/// reader prefers the environment and the environment still held the value
/// the process started with. A key the caller's own shell set is not in here
/// and keeps winning, as it always has.
fn seeded() -> &'static std::sync::Mutex<std::collections::BTreeSet<String>> {
    static SEEDED: std::sync::OnceLock<std::sync::Mutex<std::collections::BTreeSet<String>>> =
        std::sync::OnceLock::new();
    SEEDED.get_or_init(|| std::sync::Mutex::new(std::collections::BTreeSet::new()))
}

/// Whether `key`'s environment value came from the config file rather than
/// from whoever started this process.
#[must_use]
pub fn seeded_from_file(key: &str) -> bool {
    seeded()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .contains(key)
}

/// Keep the environment in step with a value just written to the file, for a
/// key the file put there in the first place.
fn reseed(key: &str, value: &str) {
    if !key.bytes().any(|byte| byte.is_ascii_uppercase()) {
        return;
    }
    if !seeded_from_file(key) && std::env::var_os(key).is_some() {
        return;
    }
    seeded()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(key.to_string());
    if value.trim().is_empty() {
        std::env::remove_var(key);
    } else {
        let values = read_path(&path()).unwrap_or_default();
        std::env::set_var(key, expand(value, &values));
    }
}

/// Read a boolean setting. Environment values win for uppercase settings; this
/// also works before [`load`], which keeps Rebis workspace tests and embedders
/// independent of the binary entry point.
pub fn enabled(key: &str) -> bool {
    let value = if key.bytes().any(|byte| byte.is_ascii_uppercase()) {
        std::env::var(key).ok().or_else(|| read_value(key))
    } else {
        read_value(key)
    };
    value.as_deref().is_some_and(truthy)
}

/// Persist one setting while preserving the comments, order, and all unrelated
/// values in the file. Creating a setting also creates the full defaults file.
pub fn set_value(key: &str, value: &str) -> Result<PathBuf, String> {
    validate_value(key, value)?;
    let path = path();
    ensure_config(&path)
        .map_err(|error| format!("could not create {}: {error}", path.display()))?;
    set_value_at(&path, key, value)
        .map_err(|error| format!("could not write {}: {error}", path.display()))?;
    reseed(key, value);
    Ok(path)
}

/// Reject values that cannot round-trip through the line-based config file.
/// Credentials belong to the separate owner-only store.
pub fn validate_value(key: &str, value: &str) -> Result<(), String> {
    if !CONFIG_KEYS.contains(&key) {
        return Err(format!("unknown persistent setting: {key}"));
    }
    if value.contains(['\n', '\r', '\0']) {
        return Err(format!(
            "{key} must be a single line without NUL characters"
        ));
    }
    let trimmed = value.trim();
    if !trimmed.is_empty()
        && !trimmed.contains("${")
        && documentation(key)
            .is_some_and(|doc| matches!(doc.kind, ValueKind::Integer | ValueKind::DurationSeconds))
        && trimmed.parse::<u64>().is_err()
    {
        return Err(format!(
            "{key} must be a non-negative whole number or empty"
        ));
    }
    Ok(())
}

/// Replace the complete non-secret configuration with the documented defaults.
/// Provider credentials are stored separately and are never touched.
pub fn restore_defaults() -> Result<PathBuf, String> {
    let path = path();
    restore_defaults_at(&path)
        .map_err(|error| format!("could not restore {}: {error}", path.display()))?;
    let values = read_path(&path).unwrap_or_default();
    let keys: Vec<String> = seeded()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .cloned()
        .collect();
    for key in keys {
        reseed(&key, values.get(&key).map_or("", String::as_str));
    }
    Ok(path)
}

fn truthy(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

/// Read a string setting from the config file.
pub fn value(key: &str) -> Option<String> {
    read_value(key)
}

/// Read a setting the way every setting is meant to be read: environment
/// first, then the config file.
///
/// Most callers used `std::env::var` directly, which works in the binary only
/// because [`load`] copies every `KAOS_*` value from the file into the
/// environment at startup. That is a real mechanism and it is load-bearing —
/// but it makes correctness depend on a call having happened somewhere else,
/// and it silently does nothing for a caller that never made it: an embedder,
/// a test, a library path that reads a setting before the entry point ran.
///
/// Reading both here removes that dependency. A setting means the same thing
/// wherever it is read from, whether or not the process bootstrapped.
///
/// Environment first so a one-off `KEY=… kaos …` still wins over a durable
/// preference — the precedence [`enabled`] already used for booleans.
#[must_use]
pub fn setting(key: &str) -> Option<String> {
    std::env::var(key)
        .ok()
        .filter(|found| !found.trim().is_empty())
        .or_else(|| read_value(key))
        .map(|found| found.trim().to_string())
        .filter(|found| !found.is_empty())
}

/// The same, parsed as a number.
///
/// A value that does not parse, or is zero where zero is meaningless, answers
/// `None` rather than a guess — a timeout of zero is not a shorter timeout.
#[must_use]
pub fn positive_number(key: &str) -> Option<u64> {
    setting(key)
        .and_then(|found| found.parse::<u64>().ok())
        .filter(|number| *number > 0)
}

/// Serialises tests that mutate the process-wide `KAOS_*` environment.
///
/// A setting read through [`setting`] sees whichever test wrote last, so two
/// tests writing the same key in one test binary race. Take the lock, change
/// what you need, and restore it before the guard drops.
#[doc(hidden)]
pub fn test_env_lock() -> &'static std::sync::Mutex<()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    &LOCK
}

/// One agentic `bash` action's default deadline, resolved the way the chat
/// timeout is: its own key, then the completion timeout when it is higher,
/// then the 180-second floor.
///
/// The conductor used to fall back to a flat 180 on its own while the front
/// end's agentic leaves assumed 600 — on a host configured for slower
/// completions every agentic bash action was killed at a fraction of the
/// turn's own budget, and two paths disagreed about one key.
#[must_use]
pub fn bash_timeout_s() -> u64 {
    positive_number("KAOS_BASH_TIMEOUT_S")
        .unwrap_or_else(|| positive_number("KAOS_TIMEOUT_S").unwrap_or(180).max(180))
}

/// The default per-turn command budget: the shell commands one deciding turn
/// may run to look before it must answer or delegate the rest. Measured
/// before the bound — see [`command_budget`].
pub const DEFAULT_COMMAND_BUDGET: usize = 12;

/// The ceiling on a configured command budget. A number the operator wrote is
/// a judgement, not permission to let one deciding turn run the shell
/// unbounded; past this, the built-in bound holds.
pub const COMMAND_BUDGET_CEILING: usize = 64;

/// The per-turn command budget behind the conductor's `bash_allowance`: the
/// shell commands one deciding turn may run to look.
///
/// Measured before the bound: 1,364 bash calls against 2 rebis proposals over
/// 127 working turns, most of them upward reviews re-verifying a God's report
/// line by line — five to fifteen minutes each. A window sized from that
/// measurement alone let an ordinary six-command investigation turn run dry,
/// so the default is generous rather than minimal.
///
/// Unset, zero, and not-a-number all answer [`DEFAULT_COMMAND_BUDGET`] — a
/// zero budget is not a shorter one — and a value past
/// [`COMMAND_BUDGET_CEILING`] sits at the ceiling.
#[must_use]
pub fn command_budget() -> usize {
    positive_number("KAOS_COMMAND_BUDGET")
        .map_or(DEFAULT_COMMAND_BUDGET, |n| n as usize)
        .min(COMMAND_BUDGET_CEILING)
}

/// One server-side chat turn's deadline, resolved the way the interactive
/// front end resolves it: its own key, then the completion timeout, then the
/// 180-second floor.
///
/// Five server-side minds — the god worker, the god manager, the hint oracle
/// and the universe's hint and delivery dispatch — each used to fall back to
/// a flat 180 on their own while `/chat` fell back to `max(KAOS_TIMEOUT_S,
/// 180)`. On a host configured with `KAOS_TIMEOUT_S = 600` a worker was given
/// a third of the time the front end had for the same answer, and a slow
/// provider response did not lose a budget, it requeued the whole turn. One
/// helper, so every server-side site agrees with the front end, and one place
/// to change if the ladder ever moves again.
pub fn chat_timeout_s() -> u64 {
    positive_number("KAOS_CHAT_TIMEOUT_S")
        .unwrap_or_else(|| positive_number("KAOS_TIMEOUT_S").unwrap_or(180).max(180))
}

/// Read the complete persistent configuration as editable key/value data.
///
/// The visual settings surface uses this rather than parsing the file a
/// second time, so comments remain the file editor's concern while both
/// frontends agree on the effective set of configurable keys.
pub fn values() -> io::Result<BTreeMap<String, String>> {
    let path = path();
    ensure_config(&path)?;
    read_path(&path)
}

/// The documented default for one setting.
pub fn default_value(key: &str) -> Option<String> {
    parse(DEFAULT_CONFIG).remove(key)
}

fn read_value(key: &str) -> Option<String> {
    read_path(&path()).ok()?.remove(key)
}

fn read_path(path: &Path) -> io::Result<BTreeMap<String, String>> {
    fs::read_to_string(path).map(|text| parse(&text))
}

fn parse(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                return None;
            }
            let (key, value) = line.split_once('=')?;
            let key = key.trim();
            (!key.is_empty()).then(|| (key.to_string(), unquote(value.trim()).to_string()))
        })
        .collect()
}

fn unquote(value: &str) -> &str {
    if value.len() >= 2 {
        let bytes = value.as_bytes();
        if matches!(
            (bytes[0], bytes[value.len() - 1]),
            (b'"', b'"') | (b'\'', b'\'')
        ) {
            return &value[1..value.len() - 1];
        }
    }
    value
}

fn expand(value: &str, values: &BTreeMap<String, String>) -> String {
    let mut result = value.to_string();
    for _ in 0..CONFIG_KEYS.len() {
        let Some(start) = result.find("${") else {
            break;
        };
        let Some(relative_end) = result[start + 2..].find('}') else {
            break;
        };
        let end = start + 2 + relative_end;
        let key = &result[start + 2..end];
        let replacement = std::env::var(key)
            .ok()
            .or_else(|| values.get(key).cloned())
            .unwrap_or_default();
        result.replace_range(start..=end, &replacement);
    }
    result
}

fn ensure_config(path: &Path) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    match OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(mut file) => file.write_all(DEFAULT_CONFIG.as_bytes()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    }
}

fn restore_defaults_at(path: &Path) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, DEFAULT_CONFIG)
}

fn set_value_at(path: &Path, key: &str, value: &str) -> io::Result<()> {
    let text = fs::read_to_string(path)?;
    let mut found = false;
    let mut lines = Vec::new();
    for line in text.lines() {
        let parsed_key = line
            .trim()
            .split_once('=')
            .map(|(candidate, _)| candidate.trim());
        let is_legacy_vim = key == "vim_mode" && parsed_key == Some("vim");
        if parsed_key == Some(key) {
            if !found {
                lines.push(format!("{key} = {value}"));
                found = true;
            }
        } else if !is_legacy_vim {
            lines.push(line.to_string());
        }
    }
    if !found {
        lines.push(format!("{key} = {value}"));
    }
    fs::write(path, format!("{}\n", lines.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An agent turn follows the operator's level unless `KAOS_AGENT_THINK`
    /// names its own. Tested on the pure resolver, so no test mutates the
    /// process environment that parallel tests also read.
    #[test]
    fn agent_think_follows_the_global_unless_named() {
        use crate::think::Think;
        for global in [Think::Max, Think::High, Think::Medium, Think::Low, Think::Off] {
            assert_eq!(resolve_agent_think(None, global), global);
        }
        // A named agent level wins, whatever the global is.
        assert_eq!(resolve_agent_think(Some("low"), Think::Max), Think::Low);
        assert_eq!(resolve_agent_think(Some("off"), Think::Max), Think::Off);
        assert_eq!(resolve_agent_think(Some("high"), Think::Off), Think::High);
    }

    /// Every form of a `config.rebis` line reaches the run as the flag or
    /// variable it names, paths resolve against the file, and order survives.
    #[test]
    fn program_config_parses_options_and_variables() {
        let text = "; a comment\n\
                    (allow-tools)\n\
                    (auto true)\n\
                    (chaos false)\n\
                    (think max)   ; trailing comment\n\
                    (checkpoint \"log/run.checkpoint\")\n\
                    (attempts 3)\n\
                    (KAOS_REBIS_MAX_CONCURRENCY 64)\n\
                    (KAOS_MODEL \"openrouter:z-ai/glm-5.3-flash\")\n\
                    (KAOS_REBIS_MAX_CALLS \"\")\n";
        let (flags, env) = parse_program_config(text, Path::new("/repo/rebis")).unwrap();
        assert_eq!(
            flags,
            vec![
                "--allow-tools",
                "--auto",
                "--think=max",
                "--checkpoint=/repo/rebis/log/run.checkpoint",
                "--attempts=3",
            ]
        );
        assert_eq!(
            env,
            vec![
                (
                    "KAOS_REBIS_MAX_CONCURRENCY".to_string(),
                    Some("64".to_string())
                ),
                (
                    "KAOS_MODEL".to_string(),
                    Some("openrouter:z-ai/glm-5.3-flash".to_string())
                ),
                ("KAOS_REBIS_MAX_CALLS".to_string(), None),
            ]
        );
    }

    /// A typo is refused with the line, never silently dropped: a run option
    /// that quietly did nothing is exactly the failure this file exists to end.
    #[test]
    fn program_config_refuses_mistakes_with_their_line() {
        let base = Path::new("/x");
        let unknown = parse_program_config("(allow-tool)", base).unwrap_err();
        assert!(
            unknown.contains("line 1") && unknown.contains("allow-tool"),
            "{unknown}"
        );
        let missing = parse_program_config("\n(KAOS_MODEL)", base).unwrap_err();
        assert!(missing.contains("line 2"), "{missing}");
        assert!(parse_program_config("(auto maybe)", base).is_err());
        assert!(parse_program_config("(Kaos_Model x)", base).is_err());
        assert!(parse_program_config("(auto", base).is_err());
        assert!(parse_program_config("auto", base).is_err());
        assert!(parse_program_config("((auto))", base).is_err());
        assert!(parse_program_config("(checkpoint)", base).is_err());
    }

    /// The nearest file wins, searching upward from the program; an explicit
    /// path wins over discovery.
    #[test]
    fn program_config_is_found_from_the_program_upward() {
        let root = temp_path("program-config");
        let program_dir = root.join("project/rebis");
        std::fs::create_dir_all(&program_dir).unwrap();
        let program = program_dir.join("main.rebis");
        std::fs::write(&program, "(\"hi\")").unwrap();
        assert_eq!(locate_program_config(None, Some(&program)), None);
        std::fs::write(root.join("project").join(PROGRAM_CONFIG), "(auto)").unwrap();
        assert_eq!(
            locate_program_config(None, Some(&program)),
            Some(root.join("project").join(PROGRAM_CONFIG))
        );
        std::fs::write(program_dir.join(PROGRAM_CONFIG), "(dry)").unwrap();
        assert_eq!(
            locate_program_config(None, Some(&program_dir)),
            Some(program_dir.join(PROGRAM_CONFIG))
        );
        let explicit = root.join("elsewhere.rebis");
        assert_eq!(
            locate_program_config(Some(&explicit), Some(&program)),
            Some(explicit)
        );
        let read = ProgramConfig::read(&program_dir.join(PROGRAM_CONFIG)).unwrap();
        assert_eq!(read.flags, vec!["--dry"]);
        std::fs::remove_dir_all(&root).ok();
    }

    /// The file outranks the environment, and an empty value unsets.
    #[test]
    fn program_config_overrides_the_environment() {
        const KEY: &str = "KAOS_TEST_PROGRAM_CONFIG_OVERRIDE";
        const GONE: &str = "KAOS_TEST_PROGRAM_CONFIG_UNSET";
        std::env::set_var(KEY, "4");
        std::env::set_var(GONE, "x");
        let config = ProgramConfig {
            path: PathBuf::from("config.rebis"),
            flags: Vec::new(),
            env: vec![(KEY.into(), Some("64".into())), (GONE.into(), None)],
        };
        config.apply_env();
        assert_eq!(std::env::var(KEY).unwrap(), "64");
        assert!(std::env::var_os(GONE).is_none());
        std::env::remove_var(KEY);
    }

    /// `settings.env` outranks a value the global config seeded, as documented,
    /// while still yielding to one the caller exported.
    #[test]
    fn settings_env_outranks_the_global_config_but_not_the_shell() {
        const SEEDED_KEY: &str = "KAOS_TEST_BESIDE_SEEDED";
        const EXPORTED_KEY: &str = "KAOS_TEST_BESIDE_EXPORTED";
        let dir = temp_path("beside-seeded");
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join("main.rebis");
        std::fs::write(&program, "(\"hi\")").unwrap();
        std::fs::write(
            dir.join(PROGRAM_SETTINGS),
            format!("{SEEDED_KEY} = 64\n{EXPORTED_KEY} = 64\n"),
        )
        .unwrap();
        std::env::set_var(SEEDED_KEY, "4");
        seeded().lock().unwrap().insert(SEEDED_KEY.into());
        std::env::set_var(EXPORTED_KEY, "4");
        load_beside(&program).unwrap();
        assert_eq!(std::env::var(SEEDED_KEY).unwrap(), "64");
        assert_eq!(std::env::var(EXPORTED_KEY).unwrap(), "4");
        std::env::remove_var(SEEDED_KEY);
        std::env::remove_var(EXPORTED_KEY);
        std::fs::remove_dir_all(&dir).ok();
    }

    fn temp_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "kaos-config-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    /// A server-side chat turn resolves the same fallback the interactive
    /// front end does, in the order its own key, the completion timeout, floor.
    ///
    /// Every background mind used to fall back to a flat 180 on its own while
    /// `/chat` fell back to `max(KAOS_TIMEOUT_S, 180)` — on a host configured
    /// with `KAOS_TIMEOUT_S = 600` the workspace worker was given a third of
    /// the time the front end had, and a slow provider response did not lose
    /// a budget, it requeued the whole turn.
    #[test]
    fn chat_timeout_prefers_its_own_key_then_the_completion_timeout_over_the_floor() {
        let _guard = test_env_lock()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        std::env::remove_var("KAOS_CHAT_TIMEOUT_S");
        std::env::set_var("KAOS_TIMEOUT_S", "600");
        assert_eq!(
            chat_timeout_s(),
            600,
            "the completion timeout is the fallback, not 180"
        );
        std::env::set_var("KAOS_CHAT_TIMEOUT_S", "90");
        assert_eq!(chat_timeout_s(), 90, "its own key pins it");
        std::env::remove_var("KAOS_CHAT_TIMEOUT_S");
        std::env::set_var("KAOS_TIMEOUT_S", "0");
        assert_eq!(
            chat_timeout_s(),
            180,
            "zero is not a timeout; the floor holds"
        );
        std::env::set_var("KAOS_TIMEOUT_S", "120");
        assert_eq!(chat_timeout_s(), 180, "below the floor sits on the floor");
        std::env::remove_var("KAOS_TIMEOUT_S");
    }

    /// The per-turn command budget reads its key like every other numeric
    /// setting: unset, zero and not-a-number fall to the measured default, an
    /// operator's number passes through, and a number past the built-in
    /// ceiling sits at the ceiling rather than lifting it.
    #[test]
    fn command_budget_defaults_overrides_and_caps() {
        let _guard = test_env_lock()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        struct Restore(Option<std::ffi::OsString>);
        impl Drop for Restore {
            fn drop(&mut self) {
                match self.0.take() {
                    Some(found) => std::env::set_var("KAOS_COMMAND_BUDGET", found),
                    None => std::env::remove_var("KAOS_COMMAND_BUDGET"),
                }
            }
        }
        let _restore = Restore(std::env::var_os("KAOS_COMMAND_BUDGET"));

        // Unset: the measured, generous default.
        std::env::remove_var("KAOS_COMMAND_BUDGET");
        assert_eq!(command_budget(), 12);
        // Zero is not a budget; neither is garbage. Both fall to the default.
        for garbage in ["0", "", "three", "-4"] {
            std::env::set_var("KAOS_COMMAND_BUDGET", garbage);
            assert_eq!(command_budget(), 12, "garbage {garbage:?} fell through");
        }
        // A normal override passes through.
        std::env::set_var("KAOS_COMMAND_BUDGET", "64");
        assert_eq!(command_budget(), 64);
        // Past the built-in ceiling it sits at the ceiling.
        std::env::set_var("KAOS_COMMAND_BUDGET", "100");
        assert_eq!(command_budget(), 64);
    }

    /// One agentic bash action's default resolves the same ladder the chat
    /// timeout does: its own key, then the completion timeout, then the
    /// 180-second floor.
    ///
    /// The conductor used to fall back to a flat 180 on its own while the
    /// front end's agentic leaves assumed 600 — on a host configured for
    /// 600-second completions, every agentic bash action was killed at less
    /// than a third of the turn's own budget, and two paths disagreed about
    /// one key.
    #[test]
    fn bash_timeout_prefers_its_own_key_then_the_completion_timeout_over_the_floor() {
        let _guard = test_env_lock()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // The host's own config file would answer every assertion for us, so
        // read the ladder from an empty home: the test means the same thing
        // on a host that pins these keys and one that has never heard of them.
        struct Restore(Vec<(&'static str, Option<std::ffi::OsString>)>);
        impl Drop for Restore {
            fn drop(&mut self) {
                for (key, value) in self.0.drain(..) {
                    match value {
                        Some(found) => std::env::set_var(key, found),
                        None => std::env::remove_var(key),
                    }
                }
            }
        }
        let _home = Restore(vec![
            ("XDG_CONFIG_HOME", std::env::var_os("XDG_CONFIG_HOME")),
            ("HOME", std::env::var_os("HOME")),
            (
                "KAOS_BASH_TIMEOUT_S",
                std::env::var_os("KAOS_BASH_TIMEOUT_S"),
            ),
            ("KAOS_TIMEOUT_S", std::env::var_os("KAOS_TIMEOUT_S")),
        ]);
        let empty_home = temp_path("empty-home");
        std::fs::create_dir_all(&empty_home).unwrap();
        std::env::set_var("XDG_CONFIG_HOME", &empty_home);
        std::env::remove_var("HOME");
        std::env::remove_var("KAOS_BASH_TIMEOUT_S");
        std::env::remove_var("KAOS_TIMEOUT_S");

        assert_eq!(bash_timeout_s(), 180, "no key anywhere sits on the floor");
        std::env::set_var("KAOS_TIMEOUT_S", "600");
        assert_eq!(
            bash_timeout_s(),
            600,
            "the completion timeout lifts the bash default off the floor"
        );
        std::env::set_var("KAOS_TIMEOUT_S", "120");
        assert_eq!(bash_timeout_s(), 180, "below the floor sits on the floor");
        std::env::set_var("KAOS_BASH_TIMEOUT_S", "90");
        assert_eq!(bash_timeout_s(), 90, "its own key pins it as-is");
        std::env::remove_var("KAOS_BASH_TIMEOUT_S");
        std::env::remove_var("KAOS_TIMEOUT_S");
        let _ = std::fs::remove_dir_all(&empty_home);
    }

    /// A program carries its own settings, and running it is enough to get them.
    ///
    /// This is the property that makes one command sufficient. `rebis-money`'s
    /// loop is written never to end and needs an expansion budget three orders
    /// of magnitude above the default; before this it got that budget only if
    /// the person launching it had read the README and sourced a file first,
    /// which meant it was never right under a supervisor.
    /// The names are bound rather than written inline because
    /// `tests/env_inventory.rs` scans the workspace for `env::var("…")` with a
    /// literal and fails on any name in neither documentation list. These are
    /// fixtures this test invents, not settings Kaos reads, so they must not
    /// register as a surface someone has to document — and the scanner must
    /// stay literal-matching, which is what makes it catch a real one.
    #[test]
    fn a_program_carries_its_own_settings() {
        let budget = "KAOS_TEST_BESIDE_BUDGET";
        let already = "KAOS_TEST_BESIDE_ALREADY";
        let unknown = "REBIS_MONEY_TEST_COIN";

        let directory = temp_path("beside");
        std::fs::create_dir_all(&directory).unwrap();
        let program = directory.join("main.rebis");
        std::fs::write(&program, "|1|").unwrap();
        std::fs::write(
            directory.join(PROGRAM_SETTINGS),
            format!(
                "# a program's own budget\n\
                 {budget} = 200000\n\
                 {already} = from the file\n\
                 {unknown} = BTC\n"
            ),
        )
        .unwrap();

        // An explicit environment value still wins: the person launching the
        // run is outside the program and outranks it.
        std::env::set_var(already, "from the caller");

        let loaded = load_beside(&program).unwrap();
        assert_eq!(
            loaded.as_deref(),
            Some(directory.join(PROGRAM_SETTINGS).as_path())
        );
        assert_eq!(std::env::var(budget).as_deref(), Ok("200000"));
        assert_eq!(
            std::env::var(already).as_deref(),
            Ok("from the caller"),
            "an already-set variable is never overwritten"
        );
        // Not filtered against CONFIG_KEYS: a program states what IT needs, and
        // that legitimately includes variables Kaos has never heard of.
        assert_eq!(std::env::var(unknown).as_deref(), Ok("BTC"));

        for key in [budget, already, unknown] {
            std::env::remove_var(key);
        }
        let _ = std::fs::remove_dir_all(&directory);
    }

    /// A program with no settings file is the ordinary case and must stay
    /// silent — writing defaults next to someone's source because they ran it
    /// once would be a surprise, and in a repository a spurious diff.
    #[test]
    fn a_program_without_settings_creates_nothing() {
        let directory = temp_path("bare");
        std::fs::create_dir_all(&directory).unwrap();
        let program = directory.join("main.rebis");
        std::fs::write(&program, "|1|").unwrap();

        assert_eq!(load_beside(&program).unwrap(), None);
        assert!(!directory.join(PROGRAM_SETTINGS).exists());
        let _ = std::fs::remove_dir_all(&directory);
    }

    /// The reader that does not depend on the entry point having run.
    ///
    /// `load` copies the file into the environment at startup, so a direct
    /// `env::var` works in the binary. It does not work for a caller that
    /// never bootstrapped, and the failure is silent — the setting simply
    /// takes its default. This reads both.
    /// A value the file seeded into the environment follows the file when it
    /// is changed; one the caller's shell set is left alone.
    #[test]
    fn a_seeded_value_follows_the_file_and_a_shell_value_does_not() {
        const SEEDED: &str = "KAOS_TEST_RESEED_SEEDED";
        const SHELL: &str = "KAOS_TEST_RESEED_SHELL";
        std::env::set_var(SEEDED, "10.0.0.1");
        seeded().lock().unwrap().insert(SEEDED.into());
        reseed(SEEDED, "10.0.0.2");
        assert_eq!(std::env::var(SEEDED).unwrap(), "10.0.0.2");
        reseed(SEEDED, "");
        assert!(std::env::var_os(SEEDED).is_none());

        std::env::set_var(SHELL, "from the shell");
        reseed(SHELL, "from the file");
        assert_eq!(std::env::var(SHELL).unwrap(), "from the shell");
        std::env::remove_var(SHELL);

        const NEW: &str = "KAOS_TEST_NEW_OPTIONAL_SETTING";
        std::env::remove_var(NEW);
        reseed(NEW, "newly configured");
        assert_eq!(std::env::var(NEW).as_deref(), Ok("newly configured"));
        assert!(seeded_from_file(NEW));
        reseed(NEW, "");
        assert!(std::env::var_os(NEW).is_none());
        reseed("vim_mode", "true");
        assert!(!seeded_from_file("vim_mode"));
    }

    #[test]
    fn invalid_settings_cannot_inject_keys_or_silently_replace_numbers() {
        for (key, value) in parse(DEFAULT_CONFIG) {
            validate_value(&key, &value).unwrap();
        }
        assert!(validate_value("OPENROUTER_API_KEY", "secret").is_err());
        assert!(validate_value("KAOS_MODEL", "sim\nOPENROUTER_API_KEY=secret").is_err());
        assert!(validate_value("KAOS_MAX_TOKENS", "lots").is_err());
        assert!(validate_value("KAOS_MAX_TOKENS", "").is_ok());
        assert!(validate_value("KAOS_MAX_TOKENS", "${KAOS_NUM_PREDICT}").is_ok());
    }

    #[test]
    fn the_canonical_reader_prefers_the_environment_then_the_file() {
        std::env::set_var("KAOS_TEST_SETTING_XYZ", "from-env");
        assert_eq!(
            setting("KAOS_TEST_SETTING_XYZ").as_deref(),
            Some("from-env")
        );
        std::env::remove_var("KAOS_TEST_SETTING_XYZ");
        assert_eq!(setting("KAOS_TEST_SETTING_XYZ"), None);

        // Blank is absent, not a value: an empty line in a config file is
        // somebody clearing a setting, not setting it to nothing.
        std::env::set_var("KAOS_TEST_SETTING_XYZ", "   ");
        assert_eq!(setting("KAOS_TEST_SETTING_XYZ"), None);

        // A number that is not one, or is zero where zero is meaningless,
        // answers None rather than a guess.
        std::env::set_var("KAOS_TEST_SETTING_XYZ", "0");
        assert_eq!(positive_number("KAOS_TEST_SETTING_XYZ"), None);
        std::env::set_var("KAOS_TEST_SETTING_XYZ", "seven");
        assert_eq!(positive_number("KAOS_TEST_SETTING_XYZ"), None);
        std::env::set_var("KAOS_TEST_SETTING_XYZ", "600");
        assert_eq!(positive_number("KAOS_TEST_SETTING_XYZ"), Some(600));
        std::env::remove_var("KAOS_TEST_SETTING_XYZ");
    }

    #[test]
    fn defaults_name_every_supported_setting() {
        let values = parse(DEFAULT_CONFIG);
        assert_eq!(values.len(), CONFIG_KEYS.len());
        for key in CONFIG_KEYS {
            assert!(values.contains_key(*key), "missing default for {key}");
        }
        // The default is a Rebis program, and its price is countable by
        // reading it: five branches, five firings, nothing resolved from a
        // setting. That is the whole of what `ValueKind::Expression` promised
        // and did not deliver while this key held myth syntax.
        let myth = expand(values.get("KAOS_MYTH").unwrap(), &values);
        assert_eq!(
            myth,
            "(= task (&) ([vote] ($ task) ($ task) ($ task) ($ task) ($ task)))"
        );
        assert_eq!(myth.matches("($ task)").count(), 5);
        assert_eq!(
            values.get("KAOS_REBIS_TIMEOUT_S").map(String::as_str),
            Some("")
        );
        assert_eq!(
            values.get("KAOS_CHAT_TIMEOUT_S").map(String::as_str),
            Some("")
        );
        assert_eq!(values.get("theme").map(String::as_str), Some("dark"));
    }

    #[test]
    fn documentation_covers_exactly_the_persistent_inventory() {
        use std::collections::BTreeSet;

        let documented = CONFIG_DOCS
            .iter()
            .map(|doc| doc.key)
            .collect::<BTreeSet<_>>();
        let configured = CONFIG_KEYS.iter().copied().collect::<BTreeSet<_>>();
        assert_eq!(documented, configured);
        for doc in CONFIG_DOCS {
            assert!(!doc.summary.is_empty(), "missing summary for {}", doc.key);
            assert!(!doc.details.is_empty(), "missing details for {}", doc.key);
            assert!(!doc.example.is_empty(), "missing example for {}", doc.key);
        }
    }

    #[test]
    fn first_run_writes_defaults_but_existing_config_is_untouched() {
        let root = temp_path("first-run");
        let path = root.join("kaos/config");
        ensure_config(&path).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), DEFAULT_CONFIG);
        fs::write(&path, "KAOS_MODEL = claude\n").unwrap();
        ensure_config(&path).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "KAOS_MODEL = claude\n");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn setting_vim_preserves_the_complete_file_and_removes_legacy_alias() {
        let root = temp_path("set-value");
        let path = root.join("kaos/config");
        ensure_config(&path).unwrap();
        fs::write(&path, format!("vim = true\n{DEFAULT_CONFIG}")).unwrap();
        set_value_at(&path, "vim_mode", "true").unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(!text.lines().any(|line| line.starts_with("vim =")));
        assert_eq!(
            parse(&text).get("vim_mode").map(String::as_str),
            Some("true")
        );
        assert!(text.contains("KAOS_REBIS_MAX_CALLS = 1024"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn selected_model_replaces_the_remembered_default() {
        let root = temp_path("remember-model");
        let path = root.join("kaos/config");
        ensure_config(&path).unwrap();
        set_value_at(&path, "KAOS_MODEL", "ollama:qwen3:14b").unwrap();
        assert_eq!(
            read_path(&path)
                .unwrap()
                .get("KAOS_MODEL")
                .map(String::as_str),
            Some("ollama:qwen3:14b")
        );
        assert_eq!(
            fs::read_to_string(&path)
                .unwrap()
                .lines()
                .filter(|line| line.starts_with("KAOS_MODEL ="))
                .count(),
            1
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn restoring_replaces_custom_values_with_the_complete_defaults() {
        let root = temp_path("restore");
        let path = root.join("kaos/config");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "KAOS_MODEL = claude:opus\ncustom = retained?\n").unwrap();

        restore_defaults_at(&path).unwrap();

        assert_eq!(fs::read_to_string(&path).unwrap(), DEFAULT_CONFIG);
        assert_eq!(parse(DEFAULT_CONFIG).len(), CONFIG_KEYS.len());
        let _ = fs::remove_dir_all(root);
    }
}
