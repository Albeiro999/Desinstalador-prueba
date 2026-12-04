//! Lector de accesos directos .lnk. (Stub: lo implementa el agente de parsers.)
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShellLink {
    pub target: Option<String>,
    pub working_dir: Option<String>,
    pub arguments: Option<String>,
    pub icon_location: Option<String>,
    pub relative_path: Option<String>,
    pub env_target: Option<String>,
}
pub fn parse(_bytes: &[u8]) -> Option<ShellLink> { None }
