use crate::{
    data::*,
    error::{Error, Result},
};
use regex::Regex;
use std::sync::LazyLock;

static LANGUAGE: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../shared/business/locales/video.json"
    ))
    .unwrap()
});

pub(crate) fn needs_focus(prompt: &str) -> bool {
    static FOCUS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(&format!("(?i){}", json_str(&LANGUAGE["defocus"]))).unwrap());
    FOCUS.is_match(prompt)
}

/// SAM needs a short phrase. Keep the requested background separate from
/// the tracked object so inpainting does not put the object back.
pub(in crate::workflows) fn removal(prompt: &str) -> Result<(String, String)> {
    static RULES: LazyLock<std::collections::HashMap<String, Regex>> = LazyLock::new(|| {
        object(&LANGUAGE["erase"])
            .iter()
            .filter_map(|(key, value)| {
                value
                    .as_str()
                    .map(|s| (key.clone(), Regex::new(s).unwrap()))
            })
            .collect()
    });
    let r = &*RULES;
    let clean = r["mention"].replace_all(prompt, "");
    let mut clauses = r["split"]
        .split(&clean)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>();
    let i = clauses
        .iter()
        .position(|s| r["verb"].is_match(s))
        .unwrap_or(0);
    let clause = if clauses.is_empty() {
        ""
    } else {
        clauses.remove(i)
    };
    let mut subject = clause;
    if let Some(verb) = r["verb"].find(clause) {
        let after = clause[verb.end()..].trim();
        let before = &clause[..verb.start()];
        subject = r["before"]
            .captures(before)
            .and_then(|c| c.get(1))
            .map_or(after, |m| m.as_str());
    }
    if let Some(extra) = r["background"].captures(clause).and_then(|c| c.get(1)) {
        clauses.insert(0, extra.as_str().trim());
    }
    if let Some(quoted) = r["quoted"].captures(clause).and_then(|c| c.get(1)) {
        subject = quoted.as_str();
    } else {
        if let Some(prefix) = r["prefix"].find(subject) {
            subject = &subject[prefix.end()..];
        }
        if let Some(suffix) = r["suffix"].find(subject) {
            subject = &subject[..suffix.start()];
        }
    }
    let subject = subject.trim().trim_matches(['\'', '"', '*', '`']).trim();
    if subject.is_empty() || subject.chars().count() > 100 {
        return Err(Error::invalid(
            "Describe what to remove in a short phrase, or put its name in quotes.",
        ));
    }
    let label = object(&LANGUAGE["erase"]["aliases"])
        .iter()
        .find(|(key, _)| subject.ends_with(key.as_str()))
        .and_then(|(_, label)| label.as_str())
        .unwrap_or(subject);
    Ok((label.to_owned(), clauses.join(". ")))
}

/// Basic H3 clips use frame alignment and sound fields. Reference and editing
/// checkpoints have their own instructions and should never get this wrapper.
pub fn prompt(w: &Value, text: String, v: &Value) -> String {
    if w["series_id"] != "minimax-h3" || text.contains("integrated_multimodal_description:") {
        return text;
    }
    let frames = (number(&v["duration"]) * 24.).round() as i64;
    let end = (frames + (5 - frames).rem_euclid(17) - 1) as f64 / 24.;
    let alignment = match json_str(&w["operation"]) {
        "text_to_video" => String::new(),
        "first_frame" => {
            "Start [Shot 1] at 0.00 seconds with <Picture 1> as the exact opening frame.\n\n".into()
        }
        "last_frame" => {
            format!("Reach <Picture 1> as the final frame of [Shot 1] at {end:.2} seconds.\n\n")
        }
        "first_last_frame" => format!(
            "Align <Picture 1> with 0.00 seconds and <Picture 2> with {end:.2} seconds in [Shot 1].\n\n"
        ),
        _ => return text,
    };
    let shot = if text.starts_with("[Shot 1]") {
        ""
    } else {
        "[Shot 1] "
    };
    format!(
        "{alignment}integrated_multimodal_description: {shot}{text}\noverall_soundscape: Match the scene and action described above.\nnon_diegetic_music: Only as requested in the shot."
    )
}
