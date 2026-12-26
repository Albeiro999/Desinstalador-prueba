//! # raiz-core
//!
//! Motor de Raíz, el desinstalador que quita los programas de raíz:
//!
//! 1. [`inventory`] lee los programas instalados (registro + Microsoft Store).
//! 2. [`engine::Engine::prepare`] recuerda dónde vivía el programa antes de desinstalarlo.
//! 3. Se ejecuta el desinstalador oficial (o se le pide a su lanzador, como Steam) y se
//!    espera a que termine de verdad ([`wait`]). Si no puede preguntar, lo del usuario queda antes
//!    a salvo ([`rescue`]).
//! 4. [`scan`] busca los restos con pruebas y un nivel de confianza para cada uno.
//! 5. [`quarantine`] los mueve a una cuarentena recuperable en vez de borrarlos.
//!
//! Además: [`orphans`] busca lo que dejaron programas que ya no están, [`cleanup`] vacía
//! archivos temporales, [`startup`] enseña lo que arranca con Windows y [`history`] recuerda
//! lo que se quitó. [`menu`] pone «Desinstalar con Raíz» en el botón derecho. [`text`] tiene los textos que comparten la interfaz y la CLI.
//!
//! Todo el acceso al sistema pasa por [`platform::Platform`], así el motor se prueba
//! en cualquier sistema con datos en memoria ([`mem`], [`demo`]).

pub mod cleanup;
pub mod cmdline;
pub mod demo;
pub mod engine;
pub mod history;
pub mod inventory;
pub mod lnk;
pub mod mem;
pub mod menu;
pub mod model;
pub mod msi;
pub mod names;
pub mod orphans;
pub mod personal;
pub mod platform;
pub mod quarantine;
pub mod rescue;
pub mod safety;
pub mod scan;
mod signs;
pub mod startup;
mod store;
pub mod sys;
pub mod tasks;
pub mod text;
pub mod update;
pub mod usage;
pub mod wait;
pub mod winpath;

pub use engine::Engine;
pub use model::*;
pub use platform::Platform;
