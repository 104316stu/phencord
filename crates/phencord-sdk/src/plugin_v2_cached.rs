//! Cached settings wrapper for enabled ABI v2 plugins.

#![forbid(unsafe_code)]

use crate::context::Cx;
use crate::context_v2::CxV2;
use crate::plugin::PluginError;
use crate::plugin_v2::{HostApiV2, PluginV2};
use crate::settings::Settings;

/// Holds an enabled ABI v2 plugin paired with its cached settings snapshot.
pub struct CachedPluginV2<P: PluginV2> {
    plugin: P,
    settings: Option<P::Settings>,
}

impl<P: PluginV2> CachedPluginV2<P> {
    pub fn enable(mut plugin: P, host: &mut dyn HostApiV2) -> Result<Self, PluginError> {
        let mut cx = CxV2::new(host);
        plugin.enable_v2(&mut cx)?;
        Ok(Self {
            plugin,
            settings: Some(cx.into_settings()),
        })
    }

    pub fn disable(mut self, host: &mut dyn HostApiV2) {
        let settings = self
            .settings
            .take()
            .unwrap_or_else(|| P::Settings::load(host));
        let mut cx = CxV2::with_settings(host, settings);
        self.plugin.disable_v2(&mut cx);
    }

    pub fn with_v1_cx<R>(
        &mut self,
        host: &mut dyn HostApiV2,
        f: impl FnOnce(&mut P, &mut Cx<'_, P::Settings>) -> R,
    ) -> R {
        let settings = self
            .settings
            .take()
            .unwrap_or_else(|| P::Settings::load(host));
        let mut cx = Cx::with_settings(host, settings);
        let out = f(&mut self.plugin, &mut cx);
        self.settings = Some(cx.into_settings());
        out
    }

    pub fn with_reloaded_v1_cx<R>(
        &mut self,
        host: &mut dyn HostApiV2,
        f: impl FnOnce(&mut P, &mut Cx<'_, P::Settings>) -> R,
    ) -> R {
        let mut cx = Cx::new(host);
        let out = f(&mut self.plugin, &mut cx);
        self.settings = Some(cx.into_settings());
        out
    }

    pub fn with_cx<R>(
        &mut self,
        host: &mut dyn HostApiV2,
        f: impl FnOnce(&mut P, &mut CxV2<'_, P::Settings>) -> R,
    ) -> R {
        let settings = self
            .settings
            .take()
            .unwrap_or_else(|| P::Settings::load(host));
        let mut cx = CxV2::with_settings(host, settings);
        let out = f(&mut self.plugin, &mut cx);
        self.settings = Some(cx.into_settings());
        out
    }

    pub fn with_reloaded_cx<R>(
        &mut self,
        host: &mut dyn HostApiV2,
        f: impl FnOnce(&mut P, &mut CxV2<'_, P::Settings>) -> R,
    ) -> R {
        let mut cx = CxV2::new(host);
        let out = f(&mut self.plugin, &mut cx);
        self.settings = Some(cx.into_settings());
        out
    }
}
