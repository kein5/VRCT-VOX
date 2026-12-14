//! A fixed edge always runs from an input to its own sink. Rebuilding the
//! projection excludes cycles, extra ports, dangling nodes and arbitrary joins.
use super::*;
use crate::config::ROUTE_IDS;

const FORMATS: [(&str, u8); 4] = [
    ("txt", files::TXT),
    ("srt", files::SRT),
    ("translated_srt", files::TRANSLATED),
    ("wav", files::WAV),
];

fn port(format: &str) -> &'static str {
    if format == "wav" { "speech_audio" } else { "text" }
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Graph {
    pub schema: u64,
    pub project_id: u64,
    pub revision: u64,
    pub name: String,
    pub nodes: Vec<Value>,
    pub edges: Vec<Edge>,
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Edge {
    pub from: String,
    pub to: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub translate: Option<bool>,
}

impl Project {
    pub(super) fn graph(&self) -> Graph {
        let mut nodes = vec![
            json!({"id":"tx.translate","tab":self.tab,"own":self.own.to_stored(),"targets":self.targets.to_stored(),"engines":self.engines.to_stored()}),
            json!({"id":"out.chatbox","inputs":["text"]}),
            json!({"id":"out.caption","inputs":["text"]}),
        ];
        let mut edges = Vec::new();
        for (i, source) in files::SOURCES.iter().enumerate() {
            let (input, sink) = ROUTE_IDS[i].split_once('_').unwrap();
            debug_assert_eq!(input, *source);
            let route = self.routes.get(ROUTE_IDS[i]);
            let mut node =
                json!({"id":format!("in.{source}"),"outputs":if i<2 {vec!["text","speech_audio"]} else {vec!["text"]}});
            if route.on {
                edges.push(Edge {
                    from: format!("in.{source}:text"),
                    to: format!("out.{sink}:text"),
                    translate: Some(route.translate),
                });
            } else {
                // Disconnecting an edge does not erase its translation preference.
                node["disconnectedTranslate"] = json!(route.translate);
            }
            nodes.push(node);
            for (fmt, bit) in FORMATS {
                if self.files[i] & bit == 0 {
                    continue;
                }
                let id = format!("out.file.{source}.{fmt}");
                let port = port(fmt);
                nodes.push(json!({"id":id,"inputs":[port]}));
                edges.push(Edge {
                    from: format!("in.{source}:{port}"),
                    to: format!("{id}:{port}"),
                    translate: None,
                });
            }
        }
        Graph {
            schema: if self.has_files() { 2 } else { 1 },
            project_id: self.id,
            revision: self.revision,
            name: self.name.clone(),
            nodes,
            edges,
        }
    }

    fn file_edge(&mut self, source: &str, fmt: &str, on: bool) -> Result<()> {
        let i = files::SOURCES.iter().position(|s| *s == source).ok_or(UnsupportedInSchema)?;
        let (_, bit) = FORMATS.into_iter().find(|(f, _)| *f == fmt).ok_or(UnsupportedInSchema)?;
        if i >= 2 && bit == files::WAV {
            return Err(UnsupportedInSchema);
        }
        if on {
            self.files[i] |= bit;
        } else {
            self.files[i] &= !bit;
        }
        Ok(())
    }

    fn connection(&mut self, from: &str, to: &str, on: bool) -> Result<()> {
        let (source, input) = from
            .strip_prefix("in.")
            .unwrap_or(from)
            .split_once(':')
            .ok_or(UnsupportedInSchema)?;
        let (sink, output) = to
            .strip_prefix("out.")
            .unwrap_or(to)
            .split_once(':')
            .ok_or(UnsupportedInSchema)?;
        if input != output {
            return Err(UnsupportedInSchema);
        }
        if let Some(file) = sink.strip_prefix("file.") {
            let fmt = file.strip_prefix(&format!("{source}.")).unwrap_or(file);
            if port(fmt) != input {
                return Err(UnsupportedInSchema);
            }
            self.file_edge(source, fmt, on)
        } else {
            if input != "text" {
                return Err(UnsupportedInSchema);
            }
            self.routes
                .get_mut(&format!("{source}_{sink}"))
                .ok_or(UnsupportedInSchema)?
                .on = on;
            Ok(())
        }
    }

    fn parameter(&mut self, key: &str, value: &str) -> Result<()> {
        let boolean = || value.parse::<bool>().map_err(|_| invalid("expected true or false"));
        let parts: Vec<_> = key.split('.').collect();
        match parts.as_slice() {
            ["plan", "name"] => self.name = value.trim().into(),
            ["translate", "tab"] => self.tab = value.into(),
            ["route", id, "translate"] => self.routes.get_mut(id).ok_or(UnsupportedInSchema)?.translate = boolean()?,
            ["route", id, "on"] => self.routes.get_mut(id).ok_or(UnsupportedInSchema)?.on = boolean()?,
            ["translate", tab, field @ ..] => {
                let tab = tab
                    .strip_prefix("tab")
                    .filter(|t| TABS.contains(t))
                    .ok_or_else(|| invalid("unknown tab"))?;
                match field {
                    ["engine"] => self.engines.set(tab, if value == "DeepL" { "DeepL_API" } else { value }),
                    [group, slot, attr] => {
                        let choice = match *group {
                            "own" => self.own.tab_mut(tab),
                            "targets" => self.targets.tab_mut(tab),
                            _ => None,
                        }
                        .and_then(|slots| slots.get_mut(slot))
                        .ok_or_else(|| invalid("unknown language slot"))?;
                        match *attr {
                            "language" => choice.language = value.into(),
                            "country" => choice.country = value.into(),
                            "enable" => choice.enable = boolean()?,
                            _ => return Err(UnsupportedInSchema),
                        }
                    }
                    _ => return Err(UnsupportedInSchema),
                }
            }
            _ => return Err(UnsupportedInSchema),
        }
        Ok(())
    }

    pub(super) fn edit(&mut self, op: Edit) -> Result<()> {
        match op {
            Edit::Set { key, value } => self.parameter(&key, &value),
            Edit::Connect { from, to, on } => self.connection(&from, &to, on),
            Edit::Add { kind, id, source } => {
                let fmt = kind.strip_prefix("file.").ok_or(UnsupportedInSchema)?;
                let inferred = id
                    .as_deref()
                    .and_then(|s| s.strip_prefix("out.file."))
                    .and_then(|s| s.split_once('.'))
                    .map(|(s, _)| s);
                let source = source.as_deref().or(inferred).unwrap_or("mic");
                if id.as_ref().is_some_and(|id| *id != format!("out.file.{source}.{fmt}")) {
                    return Err(UnsupportedInSchema);
                }
                self.file_edge(source, fmt, true)
            }
            Edit::Remove { id } => {
                let (source, fmt) = id
                    .strip_prefix("out.file.")
                    .and_then(|s| s.split_once('.'))
                    .ok_or(UnsupportedInSchema)?;
                self.file_edge(source, fmt, false)
            }
        }
    }
}

impl Graph {
    pub(super) fn validate(self) -> Result<Project> {
        let tx = self.nodes.first().ok_or(UnresolvedNodes)?;
        let mut project = Project {
            id: self.project_id,
            revision: self.revision,
            name: self.name.clone(),
            tab: tx["tab"].as_str().unwrap_or_default().into(),
            own: YourLanguages::from_stored(&tx["own"]),
            targets: TargetLanguages::from_stored(&tx["targets"]),
            engines: TabEngines::from_stored(&tx["engines"]),
            routes: RouteSwitches::default(),
            files: [0; 4],
            unresolved: vec![],
        };
        for (i, id) in ROUTE_IDS.iter().enumerate() {
            let route = project.routes.get_mut(id).unwrap();
            route.on = false;
            route.translate = self
                .nodes
                .iter()
                .find(|n| n["id"] == format!("in.{}", files::SOURCES[i]))
                .and_then(|n| n["disconnectedTranslate"].as_bool())
                .unwrap_or_default();
        }
        for edge in &self.edges {
            project.connection(&edge.from, &edge.to, true)?;
            if let Some(translate) = edge.translate {
                let i = files::SOURCES
                    .iter()
                    .position(|s| edge.from == format!("in.{s}:text"))
                    .ok_or(UnsupportedInSchema)?;
                project.routes.get_mut(ROUTE_IDS[i]).unwrap().translate = translate;
            }
        }
        if project.graph() != self {
            return Err(invalid("expected canonical nodes and directed edges"));
        }
        project.checked()
    }
}
