use crate::workflows::graph;
use crate::{
    data::*,
    error::{Error, Result},
};
use serde_json::json;
use std::{collections::HashMap, sync::LazyLock};

pub(in crate::workflows) fn reference_prompt(
    prompt: &str,
    counts: &HashMap<String, usize>,
    series: &str,
    mode: &str,
) -> Result<String> {
    static REFERENCES: LazyLock<(fancy_regex::Regex, Value)> = LazyLock::new(|| {
        let locale: Value = serde_json::from_str(include_str!(
            "../../../../shared/business/locales/references.json"
        ))
        .expect("valid reference locale");
        let pattern = format!("(?i){}", json_str(&locale["mentionPattern"]));
        let regex = fancy_regex::Regex::new(&pattern).expect("valid reference pattern");
        (regex, locale["labels"].clone())
    });
    let (regex, labels) = &*REFERENCES;
    let mut out = String::new();
    let mut last = 0;
    for hit in regex.captures_iter(prompt) {
        let c = hit.map_err(|_| Error::invalid("Check the media numbers."))?;
        let m = c.get(0).unwrap();
        // Bare numbers in ordinary image descriptions can be dates or measurements.
        if mode != "r2v" && c.get(1).is_none() {
            continue;
        }
        let tag = c.get(1).or(c.get(4)).unwrap().as_str().to_lowercase();
        let n = c
            .get(3)
            .or(c.get(6))
            .unwrap()
            .as_str()
            .parse::<usize>()
            .unwrap_or(0);
        let (kind, label) = match json_str(&labels[&tag]) {
            "image" => ("image", "Picture"),
            "video" => ("video", "Video"),
            _ => ("audio", "Audio"),
        };
        if n == 0 || n > *counts.get(kind).unwrap_or(&0) {
            return Err(Error::invalid(format!(
                "No media file matches “{}”. Check the number.",
                m.as_str()
            )));
        }
        out.push_str(&prompt[last..m.start()]);
        out.push_str(&match series {
            "qwen-image" => format!("<image{n}>"),
            "flux-3-image-klein" => format!("<ref_image_{}>", n - 1),
            "krea-2" => format!("Picture {n}"),
            "minimax-h3-image" | "p-h3-image" | "pika-h3-flex" | "minimax-h3" => {
                format!("<{label} {n}>")
            }
            "bernini-r" if kind == "image" => format!("image{}", n - 1),
            "bernini-r" => "the source video".into(),
            "ltx-2.5" if kind == "image" => format!("Image {n}"),
            _ if kind == "image" => format!("image {n}"),
            _ => format!("{} {n}", label.to_lowercase()),
        });
        last = m.end();
    }
    out.push_str(&prompt[last..]);
    Ok(out)
}

/// Preserve panel order and fit each image without cropping faces or props.
pub(super) fn reference_sheet(g: &mut Value, spec: &Value, names: &[String]) -> Result<String> {
    let positions: &[&str] = match names.len() {
        1 => &["center"],
        2 => &["left", "right"],
        3 => &["left", "center", "right"],
        4 => &["top left", "top right", "bottom left", "bottom right"],
        _ => return Err(Error::invalid("Choose one to four reference images.")),
    };
    let sheet = json_str(&spec["references"]["node"]);
    let fit = g[sheet].clone();
    let dimension = |field: &str| {
        fit["inputs"][field]
            .as_u64()
            .filter(|n| *n >= 32)
            .ok_or_else(|| Error::invalid("Check the reference sheet dimensions."))
    };
    let width = dimension("target_width")?;
    let height = dimension("target_height")?;
    let columns = if names.len() == 4 {
        2
    } else {
        names.len() as u64
    };
    let rows = if names.len() == 4 { 2 } else { 1 };
    let mut canvas = String::from("sheet_background");
    g[&canvas] = json!({"class_type":"EmptyImage","inputs":{
        "width":width,"height":height,"batch_size":1,"color":0
    }});
    graph::take_node(g, json_str(&spec["inputs"][0]["node"]))?;
    let mut labels = Vec::new();
    for (i, name) in names.iter().enumerate() {
        if crate::assets::media_info(name)?.0 != "image" {
            return Err(Error::invalid("Choose a reference image."));
        }
        let source = format!("reference_image_{i}");
        let panel = format!("panel_{i}");
        let next = if i + 1 == names.len() {
            sheet.to_owned()
        } else {
            format!("canvas_{i}")
        };
        g[&source] = json!({"class_type":"LoadImage","inputs":{"image":name}});
        g[&panel] = fit.clone();
        merge(
            &mut g[&panel]["inputs"],
            &json!({
                "image":[source,0],"target_width":width/columns-8,"target_height":height/rows-8
            }),
        );
        g[&next] = json!({"class_type":"ImageCompositeMasked","inputs":{
            "destination":[canvas,0],"source":[panel,0],"resize_source":false,
            "x":i as u64 % columns * (width/columns)+4,"y":i as u64 / columns * (height/rows)+4
        }});
        canvas = next;
        labels.push(format!("Image {} at the {}", i + 1, positions[i]));
    }
    Ok(format!(
        "Reference sheet: {} on a black background.\nGenerated video: ",
        labels.join(", ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_numbers_resolve_in_both_languages() {
        let locale: Value = serde_json::from_str(include_str!(
            "../../../../shared/business/locales/references.json"
        ))
        .unwrap();
        let chinese_image = object(&locale["labels"])
            .iter()
            .find(|(alias, kind)| !alias.is_ascii() && json_str(kind) == "image")
            .unwrap()
            .0;
        let counts = HashMap::from([("image".into(), 2), ("audio".into(), 1)]);
        let prompt = format!("{chinese_image}1 and Image 2 speak using <Audio 1>. Use video 16:9.");
        assert_eq!(
            reference_prompt(&prompt, &counts, "pika-h3-flex", "r2v").unwrap(),
            "<Picture 1> and <Picture 2> speak using <Audio 1>. Use video 16:9."
        );
        assert!(reference_prompt("Image 3", &counts, "pika-h3-flex", "r2v").is_err());
    }
}
