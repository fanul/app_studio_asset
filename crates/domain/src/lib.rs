//! Asset Studio domain: the manifest model and every business rule.
//!
//! This crate knows nothing about databases, HTTP, the filesystem, the UI or an AI
//! provider. Dependency direction is one-way: `server -> infrastructure -> application
//! -> domain`. Modules follow the product's bounded areas.

pub mod assets;
pub mod characters;
pub mod export;
pub mod film;
pub mod film_plan;
pub mod generation;
pub mod items;
pub mod manifest;
pub mod media;
pub mod recipes;
pub mod relations;
pub mod shapes;
pub mod stage;
pub mod staging;
pub mod validation;
pub mod versioning;
pub mod wardrobe;
