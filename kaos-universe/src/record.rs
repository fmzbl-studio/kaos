//! Records kept as Rebis: state a person can read, written as forms.
//!
//! The Pleroma's own state is kept in its own language wherever a file is
//! the framework's to define: a plane is `plane.rebis`, a Pleroma's time is
//! `time.rebis`, an Aeon's Fates are `fates.rebis`, the lineage ledger is
//! `lineage.rebis`. Each is a list of forms — a head and quoted text, and
//! forms nested inside — parsed by the language's own reader, so a record a
//! person edits by hand is checked by the same parser a mystery is.
//!
//! Everything is quoted text: `$` weaves text, and so does a record.

use rebis_lang::Expr;

/// One argument of a form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Atom {
    Text(String),
    Form(Form),
}

/// `(head "text" (nested …) …)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Form {
    pub head: String,
    pub args: Vec<Atom>,
}

impl Form {
    #[must_use]
    pub fn new(head: &str) -> Self {
        Self {
            head: head.to_string(),
            args: Vec::new(),
        }
    }

    /// The same form with one more text argument.
    #[must_use]
    pub fn text(mut self, text: impl ToString) -> Self {
        self.args.push(Atom::Text(text.to_string()));
        self
    }

    /// The same form with one more nested form.
    #[must_use]
    pub fn form(mut self, form: Self) -> Self {
        self.args.push(Atom::Form(form));
        self
    }

    /// The text at `index`, empty when there is none or it is a form.
    #[must_use]
    pub fn at(&self, index: usize) -> &str {
        match self.args.get(index) {
            Some(Atom::Text(text)) => text,
            _ => "",
        }
    }

    /// The nested forms with this head, in order.
    pub fn forms<'a>(&'a self, head: &'a str) -> impl Iterator<Item = &'a Self> + 'a {
        self.args.iter().filter_map(move |arg| match arg {
            Atom::Form(form) if form.head == head => Some(form),
            _ => None,
        })
    }

    /// The form on one line.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = format!("({}", self.head);
        for arg in &self.args {
            out.push(' ');
            match arg {
                Atom::Text(text) => out.push_str(&quoted(text)),
                Atom::Form(form) => out.push_str(&form.render()),
            }
        }
        out.push(')');
        out
    }

    fn from_expr(expr: &Expr) -> Option<Self> {
        let Expr::Call { name, args } = expr else {
            return None;
        };
        Some(Self {
            head: name.clone(),
            args: args
                .iter()
                .filter_map(|arg| match arg {
                    Expr::Prompt(text) | Expr::Symbol(text) => Some(Atom::Text(text.clone())),
                    other => Self::from_expr(other).map(Atom::Form),
                })
                .collect(),
        })
    }
}

/// Text as a Rebis string literal: every character kept, escapes escaped.
#[must_use]
pub fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => {}
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

/// Every top-level form in `text`; nothing for text that is not Rebis.
#[must_use]
pub fn read(text: &str) -> Vec<Form> {
    match rebis_lang::parse(text) {
        Ok(Expr::Program(forms)) => forms.iter().filter_map(Form::from_expr).collect(),
        Ok(expr) => Form::from_expr(&expr).into_iter().collect(),
        Err(_) => Vec::new(),
    }
}

/// One form per line, as an append-only ledger keeps them: a line that does
/// not parse — a write cut short — costs only itself.
#[must_use]
pub fn read_lines(text: &str) -> Vec<Form> {
    text.lines()
        .map(str::trim)
        .filter(|line| line.starts_with('('))
        .flat_map(read)
        .collect()
}

/// A record file: a comment saying what it is, then one form per line.
#[must_use]
pub fn document(about: &str, forms: &[Form]) -> String {
    let mut out = String::new();
    for line in about.lines() {
        out.push_str("; ");
        out.push_str(line);
        out.push('\n');
    }
    for form in forms {
        out.push_str(&form.render());
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_reads_back_what_was_written_however_awkward_the_text() {
        let form = Form::new("clock")
            .text("aeon:lab")
            .form(
                Form::new("era")
                    .text("1")
                    .text("2")
                    .text("1/2")
                    .text("runs"),
            )
            .form(
                Form::new("era")
                    .text("say \"hi\"\n\\ back")
                    .text("")
                    .text("2")
                    .text("frozen"),
            );
        let text = document("A clock.\nTwo lines.", &[form.clone(), Form::new("empty")]);
        let back = read(&text);
        assert_eq!(back, vec![form.clone(), Form::new("empty")]);
        assert_eq!(back[0].forms("era").count(), 2);
        assert_eq!(
            back[0].forms("era").nth(1).unwrap().at(0),
            "say \"hi\"\n\\ back"
        );
        assert_eq!(
            read_lines(&format!(
                "{}\n(broken \"\n{}\n",
                form.render(),
                form.render()
            ))
            .len(),
            2
        );
        assert!(read("not rebis (").is_empty());
        assert!(read("; only a comment\n").is_empty());
    }
}
