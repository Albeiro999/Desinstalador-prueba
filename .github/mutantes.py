import sys
C = "crates/raiz-core/src/"
RULES = 'if path.ends_with("FirewallRules") => {}\n                None => p.reg.set_value(*hive, path, value).map_err(|e| e.to_string())?,'
M = {
    "comun": [(C + "scan/mod.rs", "self.vendor_dirs.push(e.path.clone());",
               "self.add(LeftoverKind::Folder, Target::Path { path: e.path.clone(), is_dir: true }, Confidence::High, Evidence::EmptyAfterCleanup);")],
    "registro": [(C + "quarantine.rs", "import_key(p, *hive, path, &tree).map_err(|e| e.to_string())?;\n            Ok(Undo::Restored { reboot: false })", "let _ = (hive, path, tree);\n            Ok(Undo::Restored { reboot: false })"),
                 (C + "quarantine.rs", "None => p.reg.set_value(*hive, path, value).map_err(|e| e.to_string())?,", "None => {}")],
    "hoy": [(C + "cleanup.rs", "JunkKind::TempDocuments | JunkKind::CrashReports => 7 * DAY", "JunkKind::TempDocuments | JunkKind::CrashReports => Duration::ZERO")],
    "tuyo": [(C + "scan/mod.rs", "Confidence::High && it.personal.is_none();", "Confidence::High;"),
             ("crates/raiz-cli/src/main.rs", "filter(|i| i.personal.is_some()) {\n        it.selected = false;", "filter(|_| false) {\n        it.selected = false;")],
    "beta": [(C + "winpath.rs", "Some(' ' | '\\t') => !name_goes_on(before, after),", "Some(' ' | '\\t') => { let _ = (before, name_goes_on); true }")],
    "cortafuegos": [(C + "quarantine.rs", "None => p.reg.set_value(*hive, path, value).map_err(|e| e.to_string())?,", "None " + RULES)],
}
for f, old, new in M.get(sys.argv[1], []):
    s = open(f, encoding="utf-8").read().replace("\r\n", "\n")
    assert s.count(old) == 1, (f, old, s.count(old))
    open(f, "w", encoding="utf-8", newline="\n").write(s.replace(old, new))
