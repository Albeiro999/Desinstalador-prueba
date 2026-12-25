def sub(f, old, new):
    s = open(f, encoding="utf-8").read().replace("\r\n", "\n")
    assert s.count(old) == 1, (f, old, s.count(old))
    open(f, "w", encoding="utf-8", newline="\n").write(s.replace(old, new))
def timed(label, expr):
    return '{ let t = std::time::Instant::now(); let r = ' + expr + '; if t.elapsed().as_millis() > 200 { eprintln!("MEDIDA {} {} ms", ' + label + ', t.elapsed().as_millis()); } r }'
m = "crates/raiz-cli/src/main.rs"
sub(m, "let mut progs = e.programs();", "let mut progs = " + timed('"programs"', "e.programs()") + ";")
sub(m, "progs.extend(e.store_programs());", "progs.extend(" + timed('"store_programs"', "e.store_programs()") + ");")
sub(m, "let procs = e.processes();\n    let usage = e.usage_index();", "let procs = " + timed('"processes"', "e.processes()") + ";\n    let usage = " + timed('"usage_index"', "e.usage_index()") + ";")
sub(m, "map(|p| (p, e.stats(p, &progs, &procs, &usage))).collect();\n\n    if json", "map(|p| (p, " + timed('&p.name', "e.stats(p, &progs, &procs, &usage)") + ")).collect();\n\n    if json")
g = "crates/raiz-core/src/engine.rs"
sub(g, "let size = dirs.iter().filter(|d| self.p.fs.exists(d)).map(|d| self.p.fs.dir_size(d)).chain(hosts.iter().map(|h| self.own_size(h))).reduce(u64::saturating_add);",
    "let size = " + timed('format!("  size {dirs:?}")', "dirs.iter().filter(|d| self.p.fs.exists(d)).map(|d| self.p.fs.dir_size(d)).chain(hosts.iter().map(|h| self.own_size(h))).reduce(u64::saturating_add)") + ";")
sub(g, "usage.last_used(&is_mine, self.own_exes(all).get(&prog.id).map_or(&[], Vec::as_slice))", timed('"  own_exes"', "usage.last_used(&is_mine, self.own_exes(all).get(&prog.id).map_or(&[], Vec::as_slice))"))
sub(g, "let texts = self.autostart_texts();", "let texts = " + timed('"  autostart"', "self.autostart_texts()") + ";")
w = "crates/raiz-core/src/sys/windows.rs"
sub(w, 'let pkgs = ps_json(\n            &format!', 'let t0 = std::time::Instant::now();\n        let pkgs = ps_json(\n            &format!')
sub(w, 'let start = ps_json("@(Get-StartApps) | ConvertTo-Json -Compress", "").unwrap_or(serde_json::Value::Null);',
    'eprintln!("MEDIDA   Get-AppxPackage {} ms", t0.elapsed().as_millis());\n        let start = ' + timed('"  Get-StartApps"', 'ps_json("@(Get-StartApps) | ConvertTo-Json -Compress", "").unwrap_or(serde_json::Value::Null)') + ';')
