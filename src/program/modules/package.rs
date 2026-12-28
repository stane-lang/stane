//! Offline distribution of a reviewed local import graph.
//! A pin is a comparison target, never an executable archive or a grant.
use super::{lock_path, regular, verified, Graph, MAX_ARCHIVE_BYTES};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

const MANIFEST_LIMIT: usize = 32 * 1024;
const PIN_LIMIT: usize = MAX_ARCHIVE_BYTES + MANIFEST_LIMIT + 16 * 1024;
const HEADER: &str = "stane-package-pin 1\n";
const INVALID: &str =
    "ST143 expected package NAME X.Y.Z followed by exact dependencies in module order";
const CHANGED: &str = "ST144 package contents or versions differ from the reviewed pin";

fn manifest_path(entry: &Path) -> PathBuf {
    entry.with_extension("stane.package")
}

fn version(text: &str) -> bool {
    let mut parts = text.split('.');
    (0..3).all(|_| {
        parts
            .next()
            .is_some_and(|s| s.parse::<u32>().is_ok_and(|number| s == number.to_string()))
    }) && parts.next().is_none()
}

struct Package<'a> {
    graph: Graph<'a>,
    manifest: String,
    permissions: String,
}

impl Package<'_> {
    fn read(entry: &Path) -> Result<Self, String> {
        let name = entry.file_stem().and_then(|s| s.to_str()).ok_or(INVALID)?;
        if entry.extension().is_none_or(|ext| ext != "stane")
            || !(1..=64).contains(&name.len())
            || !super::valid_component(name)
        {
            return Err("ST143 expected a portable lowercase package filename NAME.stane".into());
        }
        let graph = verified(entry, None)?;
        let p = &graph.program;
        if !p.agents.is_empty()
            || !p.tools.is_empty()
            || !p.flows.is_empty()
            || p.handoff().is_some()
        {
            return Err("ST143 packages support pure programs, libraries and guards only".into());
        }
        let manifest = String::from_utf8(regular(&manifest_path(entry), MANIFEST_LIMIT)?)
            .map_err(|_| INVALID)?;
        let mut lines = manifest.lines();
        let header = lines
            .next()
            .and_then(|line| line.strip_prefix(&format!("package {name} ")));
        if !header.is_some_and(version) {
            return Err(INVALID.into());
        }
        // Compare the complete closure. No manifest-controlled path is opened.
        for module in graph.units.keys() {
            let v = lines
                .next()
                .and_then(|line| line.strip_prefix(&format!("dependency {module} ")));
            if !v.is_some_and(version) {
                return Err(format!(
                    "ST143 expected exact version for dependency {module}"
                ));
            }
        }
        if lines.next().is_some() {
            return Err(INVALID.into());
        }

        // The declarations are authoritative. A package author cannot omit
        // permissions by removing a line from a hand-authored inventory.
        let mut permissions = String::new();
        if let Some(guard) = p.guard() {
            permissions.push_str(&format!("permission read {}\n", guard.register));
            for field in p.types["Facts"].keys() {
                permissions.push_str(&format!("permission read {}.{field}\n", guard.register));
            }
            if let Some(check) = &guard.screening {
                let source = if check.record == "Facts" {
                    guard.register.as_str()
                } else {
                    "request"
                };
                permissions.push_str(&format!(
                    "permission screen {}.{} from {}\n",
                    source, check.field, check.record
                ));
            }
            permissions.push_str(&format!(
                "permission write {} on {} once expires {}s\n",
                guard.operation, guard.destination, guard.seconds
            ));
        }
        Ok(Self {
            graph,
            manifest,
            permissions,
        })
    }

    fn report(&self) -> String {
        let permissions = if self.permissions.is_empty() {
            "permissions none\n"
        } else {
            &self.permissions
        };
        format!("{}\n{permissions}", self.manifest.trim_end())
    }

    // Separate the compiler-derived inventory from the exact manifest and
    // source bytes. Lengths keep source comments out of the header.
    fn snapshot(&self) -> Vec<u8> {
        let entry = &self.graph.program.sources.0[0].1;
        let mut bytes = format!(
            "{HEADER}{}manifest {}\n",
            self.permissions,
            self.manifest.len()
        )
        .into_bytes();
        bytes.extend_from_slice(self.manifest.as_bytes());
        bytes.extend_from_slice(format!("\nentry {}\n", entry.len()).as_bytes());
        bytes.extend_from_slice(entry);
        bytes.push(b'\n');
        bytes.extend(self.graph.snapshot());
        bytes
    }

    fn check(&self, pin: &Path) -> Result<(), String> {
        let reviewed = regular(pin, PIN_LIMIT)?;
        if reviewed == self.snapshot() {
            return Ok(());
        }

        // Only display identifiers from this checked graph, never old pin bytes.
        let old = std::str::from_utf8(&reviewed)
            .ok()
            .and_then(|text| text.strip_prefix(HEADER))
            .ok_or(CHANGED)?;
        // At most 32 fields, register, screening and write.
        let permissions: Vec<_> = old
            .lines()
            .take_while(|line| line.starts_with("permission "))
            .take(35)
            .collect();
        if permissions.iter().copied().ne(self.permissions.lines()) {
            let added: Vec<_> = self
                .permissions
                .lines()
                .filter(|line| !permissions.contains(line))
                .collect();
            if added.is_empty() {
                return Err("ST145 requested permissions removed. Review a fresh pin".into());
            }
            return Err(format!(
                "ST145 new requested permissions. Review before use\n{}",
                added.join("\n")
            ));
        }
        Err(CHANGED.into())
    }
}

fn create(path: &Path, data: &[u8]) -> Result<(), String> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|e| format!("cannot create {}: {e}", path.display()))?;
    let result = file.write_all(data).and_then(|_| file.sync_all());
    drop(file);
    result.map_err(|e| {
        let _ = fs::remove_file(path);
        format!("cannot finish {}: {e}", path.display())
    })
}

/// List versions and compiler-derived permissions without executing the package.
pub fn inspect(entry: &Path) -> Result<String, String> {
    Ok(Package::read(entry)?.report())
}

/// Create a new candidate pin for independent review. Never replace an old one.
pub fn pin(entry: &Path, new_pin: &Path) -> Result<String, String> {
    let package = Package::read(entry)?;
    create(new_pin, &package.snapshot())?;
    Ok(package.report())
}

/// Check the complete package against a separately trusted pin.
pub fn verify(entry: &Path, pin: &Path) -> Result<String, String> {
    let package = Package::read(entry)?;
    package.check(pin)?;
    Ok(package.report())
}

/// Copy only the verified bytes to a new directory under a trusted parent.
/// Use the same snapshot for comparison and installation, writing the entry last.
pub fn install(entry: &Path, pin: &Path, new_dir: &Path) -> Result<String, String> {
    let package = Package::read(entry)?;
    package.check(pin)?;
    let graph = &package.graph;
    let files = &graph.program.sources.0;
    let target = new_dir.join(entry.file_name().ok_or(INVALID)?);
    let mut dir = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        dir.mode(0o700);
    }
    dir.create(new_dir)
        .map_err(|e| format!("cannot create new package directory: {e}"))?;
    for (name, (index, _)) in &graph.units {
        let path = new_dir.join(format!("{}.stane", name.replace("::", "/")));
        fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
        create(&path, &files[*index].1)?;
    }
    if !graph.units.is_empty() {
        create(&lock_path(&target), &graph.snapshot())?;
    }
    create(&manifest_path(&target), package.manifest.as_bytes())?;
    create(&target, &files[0].1)?;
    Ok(package.report())
}
