//! Komet's native launcher, hosted by PixelPerch.

mod access;
mod audio;
pub mod data;
mod gaussian_blur;
mod geometry;
mod pages;
mod platform;
mod render;
mod shell;
mod start_button;
pub mod startup;
mod strings;
pub mod ui;
pub mod window;

pub(crate) use platform::{elevated, launch_as_admin};
