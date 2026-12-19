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
        let examples: Value = serde_json::from_str(include_str!(
            "../../../../shared/business/locales/examples/video.json"
        ))
        .unwrap();
        for (_, entry) in object(&examples["erase"]) {
            let (target, fill) = removal(json_str(&entry["en"])).unwrap();
            let (localized, background) = removal(json_str(&entry["zh-CN"])).unwrap();
            assert_eq!(target, localized);
            assert!(!target.is_empty() && !fill.is_empty() && !background.is_empty());
        }
        assert_eq!(
            removal("Remove the traffic cone in @video1. Continue the gray paving stones.")
                .unwrap()
                .0,
            "traffic cone"
        );
        assert_eq!(
            removal("Please remove the red bag and restore the seat.").unwrap(),
            ("red bag".into(), "restore the seat".into())
        );
        assert_eq!(
            removal("Erase “white car” from @video1, fill with grass.")
                .unwrap()
                .0,
            "white car"
        );
        assert!(removal("Remove @video1").is_err());
    }

    #[test]
    fn custom_sizes_preserve_proportions_at_any_scale() {
        let check = |x, y, a, b| {
            check_size(&json!({"edit_width":x,"edit_height":y}), Some((a, b))).is_ok()
        };
        assert!(check(640, 360, 1920, 1080));
        assert!(check(1280, 736, 1280, 736));
        assert!(check(756, 1344, 1080, 1920));
        assert!(!check(832, 480, 1920, 1080));
        assert!(check(2160, 2160, 300, 300));
        assert!(check(3840, 2160, 1920, 1080));
        assert!(!check(640, 360, 1080, 1920));
    }
}
