//! Edits to ComfyUI prompt graphs. A link is always [node id, output port].
pub(super) mod layouts;
mod validation;
pub use validation::check_prompt;

use crate::{
    data::{Object, Value, array},
    error::{Error, Result},
};
use serde_json::json;
use std::collections::{HashMap, HashSet};

pub(crate) fn loader(k: &str) -> Option<(&'static str, &'static str)> {
    match k {
        "LoadImage" => Some(("image", "image")),
        "LoadVideo" => Some(("file", "video")),
        "LoadAudio" => Some(("audio", "audio")),
        _ => None,
    }
}

type Output<'a> = (&'a str, usize);

pub(super) fn link(value: &Value) -> Option<Output<'_>> {
    let [id, port] = value.as_array()?.as_slice() else {
        return None;
    };
    Some((id.as_str()?, port.as_u64()?.try_into().ok()?))
}

fn nodes(graph: &mut Value) -> Result<&mut Object> {
    graph
        .as_object_mut()
        .ok_or_else(|| Error::invalid("Invalid workflow graph."))
}

fn node_inputs<'a>(id: &str, node: &'a mut Value) -> Result<&'a mut Object> {
    node.get_mut("inputs")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| Error::invalid(format!("Missing workflow inputs for node {id}.")))
}

pub(super) fn inputs<'a>(graph: &'a mut Value, id: &str) -> Result<&'a mut Object> {
    let node = graph
        .get_mut(id)
        .ok_or_else(|| Error::invalid(format!("Unknown workflow node {id}.")))?;
    node_inputs(id, node)
}

pub(super) fn set_input(graph: &mut Value, id: &str, field: &str, value: Value) -> Result<()> {
    inputs(graph, id)?.insert(field.to_owned(), value);
    Ok(())
}

pub(super) fn bind_inputs(graph: &mut Value, targets: &Value, value: &Value) -> Result<()> {
    for target in array(targets) {
        let [node, field] = array(target) else {
            return Err(Error::invalid("Invalid workflow input binding."));
        };
        let (Some(id), Some(key)) = (node.as_str(), field.as_str()) else {
            return Err(Error::invalid("Invalid workflow input binding."));
        };
        set_input(graph, id, key, value.clone())?;
    }
    Ok(())
}

pub(super) fn insert_node(graph: &mut Value, id: &str, node: Value) -> Result<()> {
    let nodes = nodes(graph)?;
    if nodes.contains_key(id) {
        return Err(Error::invalid(format!("Duplicate workflow node {id}.")));
    }
    nodes.insert(id.to_owned(), node);
    Ok(())
}

/// Detach a node when its consumers are being explicitly rewired by the caller.
pub(super) fn take_node(graph: &mut Value, id: &str) -> Result<Value> {
    nodes(graph)?
        .shift_remove(id)
        .ok_or_else(|| Error::invalid(format!("Unknown workflow node {id}.")))
}

pub(super) fn replace_link(
    graph: &mut Value,
    source: Output<'_>,
    target: Output<'_>,
) -> Result<()> {
    redirect(graph, source, target, None)
}

fn redirect(
    graph: &mut Value,
    source: Output<'_>,
    target: Output<'_>,
    field: Option<&str>,
) -> Result<()> {
    let replacement = json!(target);
    for (id, node) in nodes(graph)? {
        // A newly inserted stage must keep its own connection to the source.
        if id == target.0 {
            continue;
        }
        for (key, value) in node_inputs(id, node)? {
            if field.is_none_or(|name| name == key) && link(value) == Some(source) {
                *value = replacement.clone();
            }
        }
    }
    Ok(())
}

/// Route consumers through a new stage, optionally restricting it to one input field.
pub(super) fn insert_after(
    graph: &mut Value,
    source: Output<'_>,
    id: &str,
    node: Value,
    field: Option<&str>,
) -> Result<()> {
    if graph.get(source.0).is_none() {
        return Err(Error::invalid(format!(
            "Unknown workflow node {}.",
            source.0
        )));
    }
    insert_node(graph, id, node)?;
    redirect(graph, source, (id, 0), field)
}

/// Collect removals first. Adjacent omitted stages can refer to one another,
/// so each surviving input must follow its full chain of replacements.
#[derive(Default)]
pub(super) struct Prune<'a> {
    outputs: HashMap<&'a str, Vec<Value>>,
}

impl<'a> Prune<'a> {
    // A branch can include a guide already registered for bypass.
    pub fn remove(&mut self, id: &'a str) {
        self.outputs.entry(id).or_default();
    }

    pub fn replace(&mut self, id: &'a str, outputs: Vec<Value>) {
        self.outputs.insert(id, outputs);
    }

    pub fn bypass(&mut self, graph: &Value, id: &'a str, fields: &[&str]) {
        self.replace(
            id,
            fields
                .iter()
                .map(|field| graph[id]["inputs"][*field].clone())
                .collect(),
        );
    }

    fn resolve<'b>(&'b self, mut value: &'b Value) -> Result<Option<&'b Value>> {
        let mut seen = HashSet::new();
        while let Some((id, port)) = link(value)
            && let Some(outputs) = self.outputs.get(id)
        {
            if outputs.is_empty() {
                return Ok(None);
            }
            if !seen.insert((id, port)) {
                return Err(Error::invalid("The workflow contains a cycle."));
            }
            value = outputs.get(port).filter(|v| !v.is_null()).ok_or_else(|| {
                Error::invalid(format!(
                    "Missing replacement for workflow output {id}.{port}."
                ))
            })?;
        }
        Ok(Some(value))
    }

    pub fn apply(self, graph: &mut Value) -> Result<()> {
        if self.outputs.is_empty() {
            return Ok(());
        }
        for id in self.outputs.keys() {
            take_node(graph, id)?;
        }
        for (id, node) in nodes(graph)? {
            let inputs = node_inputs(id, node)?;
            let mut disconnected = Vec::new();
            for (field, value) in inputs.iter_mut() {
                if link(value).is_some_and(|(id, _)| self.outputs.contains_key(id)) {
                    match self.resolve(value)? {
                        Some(target) => *value = target.clone(),
                        None => disconnected.push(field.clone()),
                    }
                }
            }
            for field in disconnected {
                inputs.shift_remove(&field);
            }
        }
        Ok(())
    }
}

pub(super) fn remove_branch<'a>(
    graph: &mut Value,
    ids: impl IntoIterator<Item = &'a str>,
) -> Result<()> {
    let mut prune = Prune::default();
    for id in ids {
        prune.remove(id);
    }
    prune.apply(graph)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_after_preserves_source_and_unrelated_fields_and_ports() {
        let mut g = json!({
            "loader":{"inputs":{}},
            "a":{"inputs":{"model":["loader",0],"clip":["loader",0]}},
            "b":{"inputs":{"model":["loader",1]}},
            "c":{"inputs":{"model":["loader",0]}}
        });
        let adapter = json!({"inputs":{"model":["loader",0]}});
        insert_after(
            &mut g,
            ("loader", 0),
            "adapter",
            adapter.clone(),
            Some("model"),
        )
        .unwrap();
        assert_eq!(g["adapter"], adapter);
        assert_eq!(g["a"]["inputs"]["model"], json!(["adapter", 0]));
        assert_eq!(g["c"]["inputs"]["model"], json!(["adapter", 0]));
        assert_eq!(g["a"]["inputs"]["clip"], json!(["loader", 0]));
        assert_eq!(g["b"]["inputs"]["model"], json!(["loader", 1]));
    }

    #[test]
    fn branch_removal_disconnects_only_real_links() {
        let mut g = json!({
            "unused":{"inputs":{}},
            "output":{"inputs":{
                "gone":["unused",1], "name":"unused", "literal":null,
                "array":["unused",0,2], "invalid":["unused","0"], "other":["unused2",0]
            }}
        });
        remove_branch(&mut g, ["unused"]).unwrap();
        assert_eq!(
            g,
            json!({"output":{"inputs":{
                "name":"unused", "literal":null, "array":["unused",0,2],
                "invalid":["unused","0"], "other":["unused2",0]
            }}})
        );
    }

    #[test]
    fn chained_bypasses_resolve_each_output_independent_of_removal_order() {
        let mut g = json!({
            "base":{"inputs":{}},
            "size":{"inputs":{}},
            "first":{"inputs":{"a":["base",2],"b":["size",1],"c":["base",0]}},
            "last":{"inputs":{"a":["first",1],"b":["first",0],"c":["first",2]}},
            "out":{"inputs":{"width":["size",0],"x":["last",0],"y":["last",1],"z":["last",2]}}
        });
        let mut prune = Prune::default();
        prune.bypass(&g, "last", &["a", "b", "c"]);
        prune.replace("size", vec![json!(768), json!(512)]);
        prune.bypass(&g, "first", &["a", "b", "c"]);
        prune.remove("last");
        prune.apply(&mut g).unwrap();
        assert_eq!(
            g,
            json!({
                "base":{"inputs":{}},
                "out":{"inputs":{"width":768,"x":512,"y":["base",2],"z":["base",0]}}
            })
        );
    }

    #[test]
    fn bypass_rejects_cycles_and_missing_used_ports() {
        for (input, port, message) in [
            (json!(["guide", 0]), 0, "cycle"),
            (json!(["base", 0]), 1, "guide.1"),
            (Value::Null, 0, "guide.0"),
        ] {
            let mut g = json!({
                "guide":{"inputs":{"positive":input}},
                "out":{"inputs":{"value":["guide",port]}}
            });
            let mut prune = Prune::default();
            prune.bypass(&g, "guide", &["positive"]);
            assert!(
                prune
                    .apply(&mut g)
                    .unwrap_err()
                    .to_string()
                    .contains(message)
            );
        }
    }

    #[test]
    fn invalid_edits_do_not_overwrite_or_create_nodes() {
        let mut g = json!({"a":{"inputs":{}}, "b":{"inputs":{"model":["a",0]}}});
        let original = g.clone();
        assert!(insert_after(&mut g, ("a", 0), "b", json!({"inputs":{}}), None).is_err());
        assert!(set_input(&mut g, "missing", "field", json!(1)).is_err());
        assert!(take_node(&mut g, "missing").is_err());
        assert!(insert_after(&mut g, ("missing", 0), "new", json!({"inputs":{}}), None).is_err());
        assert!(bind_inputs(&mut g, &json!([["a", 0]]), &json!(42)).is_err());
        assert_eq!(g, original);
    }
}
