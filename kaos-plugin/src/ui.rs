//! Native surface protocol. Only validated data crosses the worker boundary.
use super::{list_of, Datum, Plugin};

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Mount {
    Workspace,
    Left,
    Right,
    Top,
    Bottom,
    Window,
}

#[derive(Debug, PartialEq)]
pub enum Node {
    Group(String, Vec<Node>),
    Text(String, String),
    Color([u8; 3], String),
    Progress(u8, String),
    Button(String, String),
    Input(String, String, String, String),
    Copy(String, String),
    Link(String, String),
    Rule,
    Native,
    Chart(Vec<i64>),
}
#[derive(Debug)]
pub struct Surface {
    pub mount: Mount,
    pub children: Vec<Node>,
}
impl Plugin {
    pub fn surface(&self, event: &str, value: &str) -> Result<Surface, String> {
        let args = [event, value].map(|s| Datum::Str(s.to_owned().into()));
        let root = self.fire("ui", &args).map_err(|e| e.to_string())?;
        let parts = list_of(&root, "expected a UI surface")?;
        let (kind, children) = parts.split_first().ok_or("empty surface")?;
        let mount = match string(kind)? {
            "workspace" => Mount::Workspace,
            "left" => Mount::Left,
            "right" => Mount::Right,
            "top" => Mount::Top,
            "bottom" => Mount::Bottom,
            "window" => Mount::Window,
            _ => return Err("unknown UI mount".into()),
        };
        let mut budget = Budget {
            nodes: 512,
            bytes: 262144,
            native: mount == Mount::Workspace,
        };
        let children = children
            .iter()
            .map(|item| budget.parse(item, 1))
            .collect::<Result<_, _>>()?;
        Ok(Surface { mount, children })
    }
}
fn string(d: &Datum) -> Result<&str, String> {
    if let Datum::Str(s) = d {
        Ok(s)
    } else {
        Err("expected UI string".into())
    }
}
struct Budget {
    nodes: usize,
    bytes: usize,
    native: bool,
}
impl Budget {
    fn parse(&mut self, item: &Datum, depth: usize) -> Result<Node, String> {
        if depth > 12 || self.nodes == 0 {
            return Err("UI exceeds 12 levels or 512 nodes".into());
        }
        self.nodes -= 1;
        let fields = list_of(item, "expected a widget list")?;
        let (tag, args) = fields.split_first().ok_or("empty widget")?;
        let tag = string(tag)?;
        for arg in args {
            if let Datum::Str(s) = arg {
                self.bytes = self
                    .bytes
                    .checked_sub(s.len())
                    .ok_or("UI exceeds 256 KiB")?;
            }
        }
        let text = |d: &Datum| string(d).map(str::to_owned);
        Ok(match (tag, args) {
            ("heading" | "label" | "code" | "small" | "strong", [s]) => {
                Node::Text(tag.into(), text(s)?)
            }
            ("rule", []) => Node::Rule,
            ("native", []) if self.native => {
                self.native = false;
                Node::Native
            }
            ("button", [e, s]) => Node::Button(text(e)?, text(s)?),
            ("input" | "multiline", [e, h, s]) => {
                Node::Input(tag.into(), text(e)?, text(h)?, text(s)?)
            }
            ("copy", [s, v]) => Node::Copy(text(s)?, text(v)?),
            ("link", [target, s])
                if matches!(string(target)?, "runs" | "settings" | "plugins" | "actions") =>
            {
                Node::Link(text(target)?, text(s)?)
            }
            ("progress", [Datum::Int(n), s]) if (0..=100).contains(n) => {
                Node::Progress(*n as u8, text(s)?)
            }
            ("color", [rgb, s]) => {
                let hex = string(rgb)?
                    .strip_prefix('#')
                    .filter(|x| x.len() == 6 && x.bytes().all(|b| b.is_ascii_hexdigit()))
                    .ok_or("expected #rrggbb")?;
                let [_, r, g, b] = u32::from_str_radix(hex, 16).unwrap().to_be_bytes();
                Node::Color([r, g, b], text(s)?)
            }
            ("chart", values) if (2..=512).contains(&values.len()) => Node::Chart(
                values
                    .iter()
                    .map(|x| match x {
                        Datum::Int(n) => Ok(*n),
                        _ => Err("expected chart integer"),
                    })
                    .collect::<Result<_, _>>()?,
            ),
            ("columns", _) if !(2..=4).contains(&args.len()) => {
                return Err("columns requires 2–4 children".into())
            }
            ("row" | "columns" | "group" | "card", _) => Node::Group(
                tag.into(),
                args.iter()
                    .map(|v| self.parse(v, depth + 1))
                    .collect::<Result<_, _>>()?,
            ),
            _ => return Err(format!("invalid UI widget or arguments: {tag}")),
        })
    }
}
