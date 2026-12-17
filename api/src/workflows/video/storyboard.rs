use crate::{
    data::*,
    error::{Error, Result},
    workflows::graph,
};

pub(super) fn apply<'a>(
    g: &Value,
    spec: &'a Value,
    v: &Value,
    count: usize,
    prune: &mut graph::Prune<'a>,
) -> Result<()> {
    let mut previous = 0;
    let fps = spec["output_fps"].as_f64().unwrap_or(24.);
    for (i, shot) in array(&spec["storyboard"]).iter().enumerate() {
        let index = i + 2;
        let guide = json_str(&shot["guide"]);
        if index > count {
            // A guide can forward conditioning and latent outputs independently.
            prune.bypass(g, guide, &["positive", "negative", "latent"]);
            for n in object(shot).values() {
                prune.remove(json_str(n));
            }
        } else {
            let time = number(&v[format!("shot_time_{index}")]);
            let frame = (time * fps).round_ties_even() as i64;
            if frame <= previous || time >= number(&v["duration"]) {
                return Err(Error::invalid(format!(
                    "Shot {index} must start after the previous image and before the end of the video."
                )));
            }
            previous = frame;
        }
    }

    Ok(())
}
