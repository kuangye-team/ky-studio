mod editing;
mod prompt;
mod settings;
mod storyboard;
use super::{Template, graph};
use crate::{data::*, error::Result};
pub(crate) use editing::check_size;
pub(super) use editing::{configure_edit, tracked_fill};
pub(crate) use prompt::needs_focus;
pub(super) use prompt::{prompt, removal};
pub(super) use settings::configure;

pub(super) fn bind<'a>(
    g: &mut Value,
    t: &'a Template,
    v: &Value,
    count: usize,
    prune: &mut graph::Prune<'a>,
) -> Result<()> {
    if t.catalog["edit_video"].is_object() {
        editing::bind_edit(g, t, v)?;
    } else {
        settings::video_input(g, t, v)?;
    }
    storyboard::apply(g, &t.spec, v, count, prune)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn prompt_targets_are_separate_from_the_background() {
        let example = "Remove the traffic cone in <Video 1>. Continue the gray paving stones behind it and keep their joints aligned as the camera passes.";
        let locale: Value =
            serde_json::from_str(include_str!("../../../../ssg/src/locales/zh-CN.json")).unwrap();
        for prompt in [example, locale[example].as_str().unwrap()] {
            let (target, fill) = removal(prompt).unwrap();
            assert_eq!(target, "traffic cone");
            assert!(!fill.is_empty());
        }
        assert_eq!(
            removal("Please remove the red bag and restore the seat.").unwrap(),
            ("red bag".into(), "restore the seat".into())
        );
        assert_eq!(
            removal("Erase “white car” from <video1>, fill with grass.")
                .unwrap()
                .0,
            "white car"
        );
        assert!(removal("Remove <video1>").is_err());
    }

    #[test]
    fn both_axes_obey_the_source_and_short_edge() {
        let mut w = json!({"series_id":"minimax-h3","operation":"edit_video"});
        configure_edit(&mut w, &mut json!({}));
        let check = |x, y, a, b| {
            check_size(&w, &json!({"edit_width":x,"edit_height":y}), Some((a, b))).is_ok()
        };
        assert!(check(640, 360, 1920, 1080));
        assert!(check(468, 832, 1080, 1920));
        assert!(!check(832, 480, 1920, 1080));
        assert!(!check(512, 512, 300, 300));
        assert!(!check(640, 360, 1080, 1920));
    }
}
