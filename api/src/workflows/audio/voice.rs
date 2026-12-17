use crate::{
    data::*,
    error::{Error, Result},
    workflows::Template,
};

pub(in crate::workflows) fn bind_voice(
    g: &mut Value,
    t: &Template,
    paths: &Paths,
    values: &Value,
) -> Result<()> {
    if let Some(model) = t.spec.get("voice_model") {
        let version = paths
            .get(json_str(&model["id"]))
            .map(String::as_str)
            .unwrap_or(json_str(&model["default"]));
        let option = &model["options"][version];
        let directory = option["directory"]
            .as_str()
            .ok_or_else(|| Error::invalid("Choose a voice model supported by this workflow."))?;
        // Shared nodes still require the default input for controls a version cannot use.
        if strings(&option["omit_parameters"]).any(|key| values[key] != t.catalog["defaults"][key])
        {
            return Err(Error::invalid(
                "This model does not support the selected settings.",
            ));
        }
        g[json_str(&model["node"])]["inputs"][json_str(&model["field"])] = directory.into();
    }
    Ok(())
}
