use std::sync::Mutex;
use windows::Foundation::Collections::IIterable;
use windows::{
    Foundation::{IPropertyValue, PropertyValue},
    Graphics::Effects::{
        IGraphicsEffect, IGraphicsEffect_Impl, IGraphicsEffectSource, IGraphicsEffectSource_Impl,
    },
    UI::Composition::{CompositionEffectBrush, CompositionEffectSourceParameter, Compositor},
    Win32::{
        Foundation::{E_BOUNDS, E_INVALIDARG, E_POINTER},
        Graphics::Direct2D::{
            CLSID_D2D1GaussianBlur, Common::D2D1_BORDER_MODE_HARD,
            D2D1_GAUSSIANBLUR_OPTIMIZATION_BALANCED,
        },
        System::WinRT::Graphics::Direct2D::{
            GRAPHICS_EFFECT_PROPERTY_MAPPING, GRAPHICS_EFFECT_PROPERTY_MAPPING_DIRECT,
            IGraphicsEffectD2D1Interop, IGraphicsEffectD2D1Interop_Impl,
        },
    },
    core::{AgileReference, GUID, HSTRING, Interface, PCWSTR, Result, implement, w},
};

pub fn radius_property() -> HSTRING {
    HSTRING::from("BackdropBlur.BlurAmount")
}

pub fn brush(compositor: &Compositor) -> Result<CompositionEffectBrush> {
    let source_name = HSTRING::from("desktop");
    let effect: IGraphicsEffect = GaussianBlur {
        name: Mutex::new(HSTRING::from("BackdropBlur")),
        source: AgileReference::new(
            &CompositionEffectSourceParameter::Create(&source_name)?.cast()?,
        )?,
    }
    .into();
    let properties = IIterable::<HSTRING>::from(vec![radius_property()]);
    let brush = compositor
        .CreateEffectFactoryWithProperties(&effect, &properties)?
        .CreateBrush()?;
    brush.SetSourceParameter(&source_name, &compositor.CreateBackdropBrush()?)?;
    Ok(brush)
}

#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
struct GaussianBlur {
    name: Mutex<HSTRING>,
    source: AgileReference<IGraphicsEffectSource>,
}

impl IGraphicsEffectSource_Impl for GaussianBlur_Impl {}

impl IGraphicsEffect_Impl for GaussianBlur_Impl {
    fn Name(&self) -> Result<HSTRING> {
        Ok(self
            .name
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone())
    }

    fn SetName(&self, name: &HSTRING) -> Result<()> {
        *self.name.lock().unwrap_or_else(|error| error.into_inner()) = name.clone();
        Ok(())
    }
}

impl IGraphicsEffectD2D1Interop_Impl for GaussianBlur_Impl {
    fn GetEffectId(&self) -> Result<GUID> {
        Ok(CLSID_D2D1GaussianBlur)
    }

    fn GetNamedPropertyMapping(
        &self,
        name: &PCWSTR,
        index: *mut u32,
        mapping: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING,
    ) -> Result<()> {
        if name.is_null() || index.is_null() || mapping.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe {
            if name.as_wide() != w!("BlurAmount").as_wide() {
                return Err(E_INVALIDARG.into());
            }
            index.write(0);
            mapping.write(GRAPHICS_EFFECT_PROPERTY_MAPPING_DIRECT);
        }
        Ok(())
    }

    fn GetPropertyCount(&self) -> Result<u32> {
        Ok(3)
    }

    fn GetProperty(&self, index: u32) -> Result<IPropertyValue> {
        match index {
            0 => PropertyValue::CreateSingle(0.0),
            1 => PropertyValue::CreateUInt32(D2D1_GAUSSIANBLUR_OPTIMIZATION_BALANCED.0 as u32),
            2 => PropertyValue::CreateUInt32(D2D1_BORDER_MODE_HARD.0 as u32),
            _ => return Err(E_BOUNDS.into()),
        }?
        .cast()
    }

    fn GetSource(&self, index: u32) -> Result<IGraphicsEffectSource> {
        if index != 0 {
            return Err(E_BOUNDS.into());
        }
        self.source.resolve()
    }

    fn GetSourceCount(&self) -> Result<u32> {
        Ok(1)
    }
}
