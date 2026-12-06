//! The glass material: blur + saturation + tint over what is behind the window (M1 plan §4.1).
//!
//! Windows' compositor cannot refract (no displacement, no custom shaders), so Mindoms' glass
//! is the best match within its effect graph: Gaussian blur and saturation of the host
//! backdrop, a tint layer, and an edge highlight drawn by the caller. Values come from the
//! `glass.*` design tokens.

use windows::core::{implement, Interface, Result, GUID, HSTRING, PCWSTR};
use windows::Foundation::{IPropertyValue, PropertyValue};
use windows::Graphics::Effects::{
    IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectSource_Impl, IGraphicsEffect_Impl,
};
use windows::Win32::Foundation::{E_BOUNDS, E_INVALIDARG};
use windows::Win32::Graphics::Direct2D::{
    CLSID_D2D1Composite, CLSID_D2D1Flood, CLSID_D2D1GaussianBlur, CLSID_D2D1Saturation,
};
use windows::Win32::System::WinRT::Graphics::Direct2D::{
    IGraphicsEffectD2D1Interop, IGraphicsEffectD2D1Interop_Impl, GRAPHICS_EFFECT_PROPERTY_MAPPING,
};
use windows::UI::Composition::{
    CompositionEffectBrush, CompositionEffectSourceParameter, Compositor,
};

/// One Direct2D effect node usable as a Composition effect description.
#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
struct Effect {
    clsid: GUID,
    inner: Inner,
    name: std::sync::Mutex<HSTRING>,
}

/// Property values and sources of an effect node.
struct Inner {
    props: Vec<IPropertyValue>,
    sources: Vec<IGraphicsEffectSource>,
}

// SAFETY: property values and effect descriptions are immutable after creation, and the
// Windows Runtime objects behind them (PropertyValue, effect sources) are agile.
unsafe impl Send for Inner {}
// SAFETY: as above.
unsafe impl Sync for Inner {}

impl IGraphicsEffect_Impl for Effect_Impl {
    fn Name(&self) -> Result<HSTRING> {
        Ok(self.name.lock().map(|n| n.clone()).unwrap_or_default())
    }
    fn SetName(&self, name: &HSTRING) -> Result<()> {
        if let Ok(mut n) = self.name.lock() {
            *n = name.clone();
        }
        Ok(())
    }
}

impl IGraphicsEffectSource_Impl for Effect_Impl {}

impl IGraphicsEffectD2D1Interop_Impl for Effect_Impl {
    fn GetEffectId(&self) -> Result<GUID> {
        Ok(self.clsid)
    }
    fn GetNamedPropertyMapping(
        &self,
        _name: &PCWSTR,
        _index: *mut u32,
        _mapping: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING,
    ) -> Result<()> {
        Err(E_INVALIDARG.into())
    }
    fn GetPropertyCount(&self) -> Result<u32> {
        Ok(self.inner.props.len() as u32)
    }
    fn GetProperty(&self, index: u32) -> Result<IPropertyValue> {
        self.inner
            .props
            .get(index as usize)
            .cloned()
            .ok_or_else(|| E_BOUNDS.into())
    }
    fn GetSource(&self, index: u32) -> Result<IGraphicsEffectSource> {
        self.inner
            .sources
            .get(index as usize)
            .cloned()
            .ok_or_else(|| E_BOUNDS.into())
    }
    fn GetSourceCount(&self) -> Result<u32> {
        Ok(self.inner.sources.len() as u32)
    }
}

fn effect(
    clsid: GUID,
    props: Vec<IPropertyValue>,
    sources: Vec<IGraphicsEffectSource>,
) -> IGraphicsEffect {
    Effect {
        clsid,
        inner: Inner { props, sources },
        name: Default::default(),
    }
    .into()
}

fn single(v: f32) -> Result<IPropertyValue> {
    PropertyValue::CreateSingle(v)?.cast()
}

fn uint(v: u32) -> Result<IPropertyValue> {
    PropertyValue::CreateUInt32(v)?.cast()
}

/// Glass parameters, normally from the design tokens and the user's opacity setting.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlassParams {
    /// Gaussian blur standard deviation in DIPs.
    pub blur: f32,
    /// 1.0 = unchanged.
    pub saturation: f32,
    /// Tint colour, straight RGBA in 0–1.
    pub tint: [f32; 4],
}

impl GlassParams {
    /// Parameters for the current theme and the user's glass opacity (0 = clear, 1 = opaque;
    /// macOS 27's transparency slider, default in the middle).
    pub fn for_theme(dark: bool, opacity: f32) -> Self {
        use mindoms_core::tokens as t;
        let opacity = opacity.clamp(0.0, 1.0);
        let base = if dark {
            t::GLASS_TINT_DARK.value
        } else {
            t::GLASS_TINT_LIGHT.value
        };
        // Opacity 0.5 gives the token tint; 0 halves it; 1 makes the bar nearly solid.
        let alpha = if opacity <= 0.5 {
            base * (0.5 + opacity)
        } else {
            base + (0.92 - base) * ((opacity - 0.5) * 2.0)
        };
        let rgb = if dark {
            [0.11, 0.11, 0.12]
        } else {
            [0.97, 0.97, 0.98]
        };
        GlassParams {
            blur: t::GLASS_BLUR_STD_DEV.value,
            saturation: t::GLASS_SATURATION.value,
            tint: [rgb[0], rgb[1], rgb[2], alpha.clamp(0.0, 1.0)],
        }
    }
}

/// Build a brush that renders the glass over the host backdrop (what is behind the window).
pub fn brush(compositor: &Compositor, p: GlassParams) -> Result<CompositionEffectBrush> {
    let backdrop: IGraphicsEffectSource =
        CompositionEffectSourceParameter::Create(&HSTRING::from("backdrop"))?.cast()?;
    // D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION, OPTIMIZATION (1 = balanced), BORDER_MODE (1 = hard).
    let blurred = effect(
        CLSID_D2D1GaussianBlur,
        vec![single(p.blur)?, uint(1)?, uint(1)?],
        vec![backdrop],
    );
    let saturated = effect(
        CLSID_D2D1Saturation,
        vec![single(p.saturation)?],
        vec![blurred.cast()?],
    );
    // Flood takes premultiplied RGBA.
    let a = p.tint[3];
    let tint = [p.tint[0] * a, p.tint[1] * a, p.tint[2] * a, a];
    let flood = effect(
        CLSID_D2D1Flood,
        vec![PropertyValue::CreateSingleArray(&tint)?.cast()?],
        vec![],
    );
    // D2D1_COMPOSITE_MODE_SOURCE_OVER.
    let composite = effect(
        CLSID_D2D1Composite,
        vec![uint(0)?],
        vec![saturated.cast()?, flood.cast()?],
    );
    let factory = compositor.CreateEffectFactory(&composite)?;
    let brush = factory.CreateBrush()?;
    brush.SetSourceParameter(
        &HSTRING::from("backdrop"),
        &compositor.CreateHostBackdropBrush()?,
    )?;
    Ok(brush)
}
