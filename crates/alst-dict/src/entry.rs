//! What one Yomitan term row says, taken apart: its senses, the notes beside them, and the dictionary forms it points to
//! (SPEC §7).

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Something an entry says besides its senses. The UI keeps these collapsed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub kind: NoteKind,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NoteKind {
    Grammar,
    Etymology,
    Examples,
    Synonyms,
    Antonyms,
}

/// "This word is a form of `term`", with the dictionary's own labels ("third-person plural indicative preterite").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FormOf {
    pub term: String,
    pub labels: Vec<String>,
}

/// Stored beside the senses in `local_dict_entries.data`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Data {
    /// Labels of each sense ("zoology", "obsolete"), as long as the senses; empty if no sense has any.
    #[serde(default, rename = "l", skip_serializing_if = "Vec::is_empty")]
    pub sense_labels: Vec<String>,
    #[serde(default, rename = "n", skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<Note>,
    #[serde(default, rename = "f", skip_serializing_if = "Vec::is_empty")]
    pub form_of: Vec<FormOf>,
}

impl Data {
    /// JSON, or for the many entries (over a million in a large dictionary) that only link to dictionary forms, a line for
    /// each: the form and its labels, separated by tabs.
    pub fn to_text(&self) -> String {
        if self.sense_labels.is_empty() && self.notes.is_empty() {
            let line = |f: &FormOf| std::iter::once(&f.term).chain(&f.labels).map(|t| t.replace(['\t', '\n'], " ")).collect::<Vec<_>>().join("\t");
            return self.form_of.iter().map(line).collect::<Vec<_>>().join("\n");
        }
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn from_text(text: &str) -> Self {
        if text.starts_with("{\"") {
            return serde_json::from_str(text).unwrap_or_default();
        }
        let form = |line: &str| {
            let mut parts = line.split('\t').map(String::from);
            Some(FormOf { term: parts.next()?, labels: parts.collect() })
        };
        Self { form_of: text.lines().filter_map(form).collect(), ..Self::default() }
    }
}

#[derive(Debug, Default)]
pub(crate) struct Parsed {
    pub senses: Vec<String>,
    pub data: Data,
}

/// Take a row's glossary items apart. Items without marked senses become one sense each, as plain text.
pub(crate) fn parse(items: &[Value]) -> Parsed {
    let mut out = Parsed::default();
    let mut labels = Vec::new();
    for item in items {
        if let Some(form) = form_of(item) {
            match out.data.form_of.iter_mut().find(|f| f.term == form.term) {
                Some(f) => f.labels.extend(form.labels.into_iter().filter(|l| !f.labels.contains(l)).collect::<Vec<_>>()),
                None => out.data.form_of.push(form),
            }
        } else if find(item, "glosses").is_some() {
            marked(item, &mut out, &mut labels);
        } else {
            let text = flatten(item);
            if !text.is_empty() {
                out.senses.push(text);
                labels.push(String::new());
            }
        }
    }
    if labels.iter().any(|l| !l.is_empty()) {
        out.data.sense_labels = labels;
    }
    out
}

/// Yomitan's deinflection item: `[dictionary form, [labels]]`.
fn form_of(item: &Value) -> Option<FormOf> {
    let [term, labels] = item.as_array()?.as_slice() else { return None };
    let term = term.as_str().map(str::trim).filter(|t| !t.is_empty())?;
    let labels = labels.as_array()?.iter().filter_map(Value::as_str);
    // Says only that the source page was a redirect, nothing about grammar.
    let labels = labels.filter(|l| !l.starts_with("redirected from "));
    // Some rows have the end of the label with the term: "imaginar combined with indirect object nos and …".
    let (term, rest) = term.split_once(" combined with ").map_or((term, String::new()), |(t, r)| (t, format!(" combined with {r}")));
    Some(FormOf { term: term.to_string(), labels: labels.map(|l| format!("{l}{rest}")).collect() })
}

fn content_name(v: &Value) -> Option<&str> {
    v.get("data")?.get("content")?.as_str()
}

/// The first element marked `data.content = name`.
fn find<'a>(v: &'a Value, name: &str) -> Option<&'a Value> {
    match v {
        Value::Array(a) => a.iter().find_map(|x| find(x, name)),
        Value::Object(o) if content_name(v) != Some(name) => o.get("content").and_then(|c| find(c, name)),
        Value::Object(_) => Some(v),
        _ => None,
    }
}

/// Structured content whose parts are marked: a list of `glosses`, with grammar, etymology and related words around it.
fn marked(v: &Value, out: &mut Parsed, labels: &mut Vec<String>) {
    match v {
        Value::Array(a) => a.iter().for_each(|x| marked(x, out, labels)),
        Value::Object(o) => {
            let mut note = |kind, text: String| {
                if !text.is_empty() {
                    out.data.notes.push(Note { kind, text });
                }
            };
            match content_name(v) {
                Some("Grammar-content") => note(NoteKind::Grammar, flatten(v)),
                Some("Etymology-content") => note(NoteKind::Etymology, flatten(v)),
                Some("synonyms") => note(NoteKind::Synonyms, related(v, "synonyms-list")),
                Some("antonyms") => note(NoteKind::Antonyms, related(v, "antonyms-list")),
                Some("glosses") => sense(o.get("content").unwrap_or(&Value::Null), out, labels),
                Some("backlink") => {} // links to the source pages
                _ => {
                    if let Some(c) = o.get("content") {
                        marked(c, out, labels);
                    }
                }
            }
        }
        _ => {}
    }
}

fn related(v: &Value, list: &str) -> String {
    find(v, list).map(|l| flatten(l).replace('\n', ", ")).unwrap_or_default()
}

/// One list item (or several) of `glosses`. A sub-list holds senses of its own.
fn sense(v: &Value, out: &mut Parsed, labels: &mut Vec<String>) {
    if let Value::Array(items) = v {
        items.iter().for_each(|x| sense(x, out, labels));
        return;
    }
    let (mut text, mut tags, mut examples, mut inner) = (String::new(), Vec::new(), Vec::new(), Vec::new());
    split_sense(v.get("content").unwrap_or(v), &mut text, &mut tags, &mut examples, &mut inner);
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    // "Senses relating to movement:" is a heading of the sub-list, not a meaning.
    let heading = !inner.is_empty() && (text.ends_with(':') || text.starts_with("Senses "));
    if !text.is_empty() && !heading {
        out.senses.push(text.clone());
        labels.push(tags.join(", "));
    }
    out.data.notes.extend(examples.into_iter().filter(|t| !t.is_empty()).map(|text| Note { kind: NoteKind::Examples, text }));
    let first = labels.len();
    inner.into_iter().for_each(|x| sense(x, out, labels));
    if heading {
        let heading = text.trim_end_matches([':', '.']);
        for l in &mut labels[first..] {
            *l = if l.is_empty() { heading.to_string() } else { format!("{heading}, {l}") };
        }
    }
}

fn split_sense<'a>(v: &'a Value, text: &mut String, tags: &mut Vec<String>, examples: &mut Vec<String>, inner: &mut Vec<&'a Value>) {
    match v {
        Value::Array(a) => a.iter().for_each(|x| split_sense(x, text, tags, examples, inner)),
        Value::Object(o) => match (content_name(v), o.get("tag").and_then(Value::as_str)) {
            (Some("tag"), _) => tags.push(o.get("title").and_then(Value::as_str).map_or_else(|| flatten(v), String::from)),
            (Some("example-sentence"), _) => examples.push(flatten(v).replace('\n', " — ")),
            (_, Some("ul" | "ol")) => inner.extend(o.get("content")),
            (_, Some("summary")) => {}
            (Some("details-entry-examples"), _) | (_, None | Some("span" | "a" | "ruby" | "details")) => {
                if o.contains_key("content") {
                    o.get("content").into_iter().for_each(|c| split_sense(c, text, tags, examples, inner));
                } else {
                    text.push_str(&flatten(v));
                }
            }
            _ => {
                text.push(' ');
                o.get("content").into_iter().for_each(|c| split_sense(c, text, tags, examples, inner));
                text.push(' ');
            }
        },
        v => text.push_str(v.as_str().unwrap_or("")),
    }
}

/// Reduce one glossary item (string, text/image/structured-content object) to plain text.
fn flatten(item: &Value) -> String {
    let mut out = String::new();
    flatten_into(item, &mut out);
    out.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}

fn flatten_into(v: &Value, out: &mut String) {
    match v {
        Value::String(s) => out.push_str(s),
        Value::Array(a) => a.iter().for_each(|x| flatten_into(x, out)),
        Value::Object(o) => {
            if o.get("type").and_then(Value::as_str) == Some("image") {
                return;
            }
            if let Some(Value::String(t)) = o.get("text") {
                out.push_str(t);
            }
            let block = matches!(
                o.get("tag").and_then(Value::as_str),
                Some("div" | "li" | "p" | "ul" | "ol" | "tr" | "br" | "table" | "details" | "summary")
            );
            if block {
                out.push('\n');
            }
            if let Some(c) = o.get("content") {
                flatten_into(c, out);
            }
            if block {
                out.push('\n');
            }
        }
        _ => {}
    }
}
