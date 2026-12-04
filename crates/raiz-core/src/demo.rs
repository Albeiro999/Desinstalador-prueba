//! Plataforma de demostración. (Stub: lo implementa el agente de demo.)
use std::collections::HashMap;
use std::sync::Arc;
use crate::mem::{MemFs, MemRegistry, NullSystem};
use crate::platform::{KnownDirs, Platform};

pub fn demo_platform() -> Platform {
    let dirs = KnownDirs::standard("Ana");
    Platform {
        reg: Arc::new(MemRegistry::new()),
        fs: Arc::new(MemFs::new()),
        sys: Arc::new(NullSystem::default()),
        env: Arc::new(dirs.env_map().into_iter().collect::<HashMap<_, _>>()),
        dirs,
        demo: true,
    }
}
