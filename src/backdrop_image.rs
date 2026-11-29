//! A picture as the backdrop of the window: `Context.set_backdrop_image`. The drawing and the filters are in
//! `pyegui_core::backdrop_image`; here are the arguments of the Python function.

use eframe::egui::Color32;
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

pub(crate) use pyegui_core::backdrop_image::{error, paint, Lum};
use pyegui_core::backdrop_image::Fit;

fn parse_fit(fit: &str) -> PyResult<Fit> {
    match fit {
        "cover" => Ok(Fit::Cover),
        "contain" => Ok(Fit::Contain),
        "stretch" => Ok(Fit::Stretch),
        "center" => Ok(Fit::Center),
        other => Err(PyValueError::new_err(format!("fit is \"cover\", \"contain\", \"stretch\" or \"center\", not {other:?}"))),
    }
}

/// a number for both themes, or a pair (light, dark)
pub(crate) fn pair(value: &Bound<'_, PyAny>, name: &str) -> PyResult<(f32, f32)> {
    if let Ok(v) = value.extract::<f32>() {
        return Ok((v, v));
    }
    value
        .extract::<(f32, f32)>()
        .map_err(|_| PyValueError::new_err(format!("{name} is a number, or a pair (light, dark)")))
}

fn lum(value: &Bound<'_, PyAny>) -> PyResult<Lum> {
    if let Ok(text) = value.extract::<String>() {
        return if text == "auto" { Ok(Lum::Auto) } else { Err(PyValueError::new_err("luminance is a number, \"auto\", or a pair (light, dark)")) };
    }
    Ok(Lum::Value(value.extract::<f32>()?.clamp(0.0, 4.0)))
}

/// the luminance for both themes: a value or "auto", or a pair (light, dark) of them
pub(crate) fn lum_pair(value: &Bound<'_, PyAny>) -> PyResult<(Lum, Lum)> {
    if let Ok((a, b)) = value.extract::<(Bound<'_, PyAny>, Bound<'_, PyAny>)>() {
        return Ok((lum(&a)?, lum(&b)?));
    }
    let one = lum(value)?;
    Ok((one, one))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn set(
    source: Option<&str>,
    luminance: (Lum, Lum),
    saturation: (f32, f32),
    blur: f32,
    contrast: (f32, f32),
    scrim: (f32, f32),
    tint: Color32,
    opacity: f32,
    fit: &str,
) -> PyResult<()> {
    pyegui_core::backdrop_image::set(source, luminance, saturation, blur, contrast, scrim, tint, opacity, parse_fit(fit)?);
    Ok(())
}
