# Type design

Type design is how Gluono's logic is cut into structs, enums and traits, and
how each is named. It is judgment, where
[../coding_style/rust.md](../../coding_style/rust.md) is surface.

## Example: one concept, one type

```rust
// BAD: an opaque name, a split concept, an effect fused into rendering
pub struct Manager { cfg: ConfigDocument }        // the whole document passed around
impl Manager {
    pub fn run(&self) -> Result<(), io::Error> {
        let lines = GitLines::from(&self.cfg);    // a data type for half of the concept
        let text = LinesFormatter::new().format(&lines);
        std::fs::write(&self.cfg.git_config_path, text)   // the effect fused in
    }
}

// GOOD: one renderer with the values it needs, and its applier apart
pub struct GitConfigRenderer { sites: Vec<Site>, helper_path: PathBuf, service_port: u16 }
impl GitConfigRenderer {
    pub fn new(sites: Vec<Site>, helper_path: PathBuf, service_port: u16) -> Self { ... }
    pub fn render(&self) -> String { ... }        // pure: values -> lines
}
```

## One concept, one type

| Rule | Reason |
| --- | --- |
| One cohesive concept is one type. It is never split into a configuration struct, a data struct, a renderer and an applier. | A split concept spreads one change over four files, and a reader rebuilds the concept from the pieces. |
| Rendering and applying are two concepts and two types: `GitConfigRenderer` and `GitConfigApplier`. | Rendering is pure and applying has effects ([architecture.md](architecture.md), "Render and apply are separate layers"). |
| Before a new type is added, the existing types of its module are checked for the same role. A type that shares the role takes the new work. | Two types with one role become two places to fix. |
| A closed set of choices is an `enum`: `StorageKind` with `S3`, `Directory` and `Sftp`. | A `match` then fails to compile when a choice is added and a case is missing. |

## Explicit construction

| Rule | Reason |
| --- | --- |
| A constructor takes the values its type uses, as parameters, or as one struct of named fields that holds those values alone. | The call site shows what the type depends on, and a test builds it with the values it chooses. |
| No constructor takes the whole configuration document. `config/` parses the document once, at the edge, into small types, and the caller passes each type the part it needs. | A type that takes the whole document depends on every field of it, and a reader cannot tell which. |
| A dependency's own configuration object, such as a `reqwest::Client` or an `axum::Router`, is built privately in `new`. It is no part of the type's `pub` surface. | A dependency's object in a signature ties every caller to that dependency. |

## Names read as a tree

A type's name reads as a domain, then a thing, then a role: `Git`, `Config`,
`Renderer` give `GitConfigRenderer`. A reader places the type from its name
alone, and `Manager`, `Handler` and `ConfigThing` say nothing.

| Role | Is |
| --- | --- |
| `Renderer` | A pure function from values to an artifact. |
| `Applier` | The code that checks an artifact and writes it to the system. |
| `Operator` | A driver of an external program, in `system/`. |
| `Reader`, `Writer` | Code that reads or writes one file or one source, and does nothing else. |

A kind of a site or a storage implements the trait of its module's
interface file. Its name is the kind, then the thing: `GithubSite`
implements `Site` from `sites/site.rs`, and `S3Backend` implements `Backend`
from `backends/backend.rs`. Each module keeps to one family:

| Module | Family |
| --- | --- |
| `config/` | `ConfigDocument`, `ConfigReader`, `ConfigWriter` |
| `sites/` | `Site`, `GithubSite`, `SiteDeviceLogin`, `SiteCache` |
| `backends/` | `Backend`, `S3Backend`, `DirectoryBackend` |
| `lfs/` | `LfsBatchRequest`, `LfsPointer`, `LfsCleanupPlan`, `LfsTrash` |
| `git_setup/` | `GitConfigRenderer`, `GitConfigApplier`, `GitCredentialHelper` |
| `system/` | `GitOperator`, `GitLfsOperator`, `PackageManagerOperator` |
| `platforms/` | `Platform`, `LinuxPlatform`, `MacosPlatform`, `WindowsPlatform` |
| `service/` | `ControlServer`, `ControlState` |

A concept that already has a name in its family keeps it, and no parallel
name is introduced. A new family, such as the window's types in `gluono/gui/`, is
proposed to the user with its names before the code is written. Consistent
names are worth more than short ones.
