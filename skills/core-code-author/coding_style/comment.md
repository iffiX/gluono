# Comment style

A comment names the thing and stops. It gives no reason and no caveat,
except a fact the code depends on, such as an order, a lock or a
precondition.

This page covers the comments of the Rust crates and of the page's
JavaScript alike. The shape of a Rust doc comment (`///`, `# Arguments`,
`# Errors`) is in [rust.md](rust.md), "Doc comments". The last section
covers UI copy, error messages and the size of a change. The design pages
are under `skills/core-code-author/design/`.

## What a comment is for

Every comment costs reading time. Before writing one, ask what a reader would
have to open or run to learn the same thing if the comment were gone.

| What the reader would need | Kind | How to write it |
| --- | --- | --- |
| Nothing. The name and the next lines already say it. | Redundant | Delete it. |
| Only what the thing is. | Name | A noun phrase. Siblings share one shape. |
| A scan of the whole file or type to find where a part starts. | Group title | A banner or a group title, a noun phrase with no period. Its shape copies the banners already in the file. |
| Another file, another task, or a run. | Constraint | The fact and what breaks without it, a sentence per hidden fact, three at most. An order, a lock, a precondition, a lifetime. |
| Why this design was chosen, what it used to be, what it becomes. | Rationale or history | Never in a comment. Rationale goes in the design pages, history in git. |

A caveat that names no fact, such as `Careful, this is tricky.`, fits none of
these and is deleted. A constraint that needs more than three sentences
belongs in the design pages.

## Example: the shortest sentence that names the mechanism

Both comments sit above `CLEAN_MIN_AGE_DAYS` in `gluono/core/src/constants.rs`,
the age under which a clean leaves an object alone.

```rust
// BAD, a riddle and a reason in every sentence
// How long a new object is left alone, which is how long the other side
// might take: an object uploaded there whose commit is still on its way is
// referenced by nothing visible here yet, so cleaning it would lose it.

// GOOD, names the rule and the failure it prevents
// Objects uploaded within this many days are never cleaned. The commit of
// another machine that uses one can still be unpushed.
pub const CLEAN_MIN_AGE_DAYS: u64 = 7;
```

A short comment still names the thing. A comment kept short by hiding its
subject is worse than a long one. `the other side` is a riddle for
`another machine`.

Second pair, above `SERVICE_DEV_PORT` in `gluono/core/src/constants.rs`:

```rust
// BAD
// What a checkout listens on. Under --dev the port is the next one up,
// because the installed service is what holds SERVICE_PORT.

// GOOD
// The service's port under --dev. An installed service listens on
// SERVICE_PORT.
pub const SERVICE_DEV_PORT: u16 = 23246;
```

Two rules come out of that pair. `X is what does Y` is always `X does Y`, and
`the installed service is what holds SERVICE_PORT` becomes
`an installed service listens on SERVICE_PORT`. And a comment says what a
thing is for and skips how it plays out.

## Rules

- Write the sentence, then cut every word that does not change the meaning,
  and replace every vague noun with the thing itself.
- Simple straight sentences. No parenthetical asides, no `e.g.` lists, no `()`
  explanatory parentheses, no `so that ...` tail on a comment that already
  says the thing.
- Never complexify a comment you touch. Keep it minimal or make it simpler,
  never longer. If the existing comment still suffices, keep it. If it needs a
  tweak, make the minimal edit and add no clauses.
- Match the comment style of the surrounding code, or of the reference file
  being ported from. Look at the adjacent comments and mirror their length,
  tone and density.
- On a declaration especially, prefer the shortest phrase naming what the
  item or type is. No rationale, no caveats, no trailing clauses.
- Comments, doc comments and commit messages are English only, always, with
  no second version. When you edit code carrying a non-English comment,
  translate it to English as you go. Never add a new non-English one.
- No commented-out code kept for reference, and no tombstone saying what used
  to be there. Git stores every previous version.
- Error messages say what failed and the next step. No apology, no essay.
- The test to apply: if a high school English reader cannot follow it, it is
  badly written.

## Sentence shapes

Each shape here makes a comment slow to read. The fix keeps every fact.

### The subject is a thing in the code, and the verb is what it does

Write `stores`, `returns`, `locks`, `owns`, `waits for`. Banned: `knows`,
`answers`, `says`, `sees`, `is told`, `carries`, `earns`, `takes its answer`,
`hands over`, `gives it up`, `put X in Y's hands`, and `stamp` for a record.
When the code already has a word for the thing, such as `storage`, `prefix`
or `tracked patterns`, write that word.

```rust
// The service answers git-lfs on every storage's prefix.    // BAD
// The service serves the LFS routes of every storage.       // GOOD

/// The buckets the backend knows how to reach.               // BAD
/// The storages configured on this machine.                  // GOOD, the code's word
```

### No `, which` tail on a fact

Move the detail in front of the noun, or give it a second sentence.

```rust
// The storage table, which the batch route looks a name up in.  // BAD
// Storage table. The batch route looks a name up in it.         // GOOD

// Each site's token, which signs git in on the site's host.     // BAD
// Each site's token. Git signs in to the site's host with it.   // GOOD
```

### At most one `, so` per comment

Put the result in its own sentence.

```rust
// BAD
// The local folder each repository was pointed at, keyed by repository, so
// the window can show Details and Configure LFS. It is read from the
// configuration document, so a restarted service has every folder at once.

// GOOD
// The local folder of each repository, keyed by repository. The window
// shows Details and Configure LFS for a repository that has one. It is read
// from the configuration document, so a restarted service has every folder.
```

### At most three comma pieces per sentence

An `and` list counts as one piece. Split a longer sentence in two.

```rust
// BAD, five comma pieces in one sentence
// The trash keeps, for each object it moved, the time it moved it, in the
// object's metadata or, where the storage has none, in a file beside it,
// the oldest going first.

// GOOD
// The trash records when it moved each object. The time is in the object's
// metadata, or in a file beside it on a storage without metadata.
```

### No `X, not Y` correction

Banned: `, not`, `rather than`, `instead of`. Say what the thing is.

```rust
// A tag's objects are what keeps them, not their age.   // BAD
// A tag's objects are never cleaned, whatever their age. // GOOD
```

### No vague verbs

`held` and `holds` hide the action. Write `stores`, `locks`, `owns` or
`references`. A key held down is the literal word, as in
`Whether Ctrl is held.`

```rust
/// Whether the secrets file holds a token for this site.   // BAD
/// Whether the secrets file stores a token for this site.  // GOOD
```

### `one` is a count

Write `a` everywhere else.

```rust
/// One storage this machine knows how to reach.  // BAD
/// A storage configured on this machine.         // GOOD
/// One service per machine.                      // GOOD, a count
```

### A colon opens a list, and a period ends a sentence

No colon in front of an explanation, and no semicolon between two full
sentences.

```rust
/// A forgotten storage stays in the bucket: only this machine drops it.  // BAD
/// Forgetting a storage drops it from this machine alone.                // GOOD

/// Close the server; a transfer still running fails.  // BAD
/// Close the server. A transfer still running fails.  // GOOD
```

A comment on its own line ends with a period, a bare noun phrase included. A
banner title, a group title and a short label after code on the same line take
none, since they name a thing. Older comments that miss this are fixed when
touched, never in bulk.

```rust
// GOOD, a noun phrase on its own line
// The objects being moved to the trash, by oid.

// GOOD, a banner title
// --- routes ---

// GOOD, a label after code
storages: BTreeMap<String, Storage>, // by storage name
```

## Plain items shrink to a noun phrase

```rust
/// The fields one storage's record holds.  // BAD
/// Storage record fields.                  // GOOD

/// The characters no storage name holds.   // BAD
/// Characters forbidden in a storage name. // GOOD
```

## Containers are the exception and must say how they are organized

A container comment states the key, the value, and what the order or the
index means.

```rust
/// One backend per storage, keyed by storage name, in name order.
backends: BTreeMap<String, Box<dyn Backend>>,
```

```rust
// BAD
/// The objects.
objects_by_oid: HashMap<String, ObjectRecord>,

// GOOD
/// Every object of the prefix, keyed by oid.
objects_by_oid: HashMap<String, ObjectRecord>,
```

## Sibling functions share one sentence shape

Write them like a robot.

```rust
// BAD, four shapes for four siblings
/// Human-readable form of whatever the backend failed with.
/// The words for one refusal a route returned.
/// What a configure did: the commit, then each file it wrote.
/// Why a clean did not go through, one line per object.

// GOOD, one shape
/// Describes an error of a backend.
/// Describes a refusal of a route.
/// Describes a finished configure, the commit and then each file.
/// Describes a failed clean, one line per object.
```

## Mirror the siblings

A new family member built next to existing siblings, such as the storage
kind `backends/sftp.rs` next to `backends/s3.rs`, copies the sibling's
comment style exactly: same length, same sentence shape, same density, same
placement. Open the closest sibling and change only what is semantically
different. A comment that deviates from its siblings reads as foreign.

## Never use the `--` construct

Never join clauses with `--` in a comment, for example
`move to the trash -- while keeping`. Use a period or a comma.

## No all-caps emphasis

Plain sentence case. Identifiers and real acronyms keep their own casing.

```rust
// BAD
// NEVER clean a TAG's objects. ORDER IS CONTRACT, TAGS first.

// GOOD
// A tag's objects are never cleaned. The order is a contract, tags first.
```

## No comments about the change process

A comment never says what used to be there. No "formerly", no "replaced the
old", no commented-out code kept for reference, no note that something was
renamed or dropped. A comment is copied word for word from the source being
ported, or there is no comment at all. Never write a note about how the code
got here. Git stores every previous version, and a comment repeating it is a
second copy nobody updates.

```rust
// BAD, a tombstone
// We shelled out to `git config --global` here before the renderer.
pub fn apply(lines: &str) -> Result<(), io::Error> {

// BAD, kept because deleting felt lossy
// pub fn legacy_render(config: &ConfigDocument) -> String {
//     ...

// BAD, a note on how the code got here
// New, ported.
// Formerly a String, replaced the old accessor.

// GOOD
// (no comment, or the source file's own comment copied word for word)
```

The exception is a deprecation iffi asked for. A function that still works
while its callers move off it still exists. It has `#[deprecated]` with
a note naming what replaces it.

```rust
/// Renders the git configuration lines of the first release.
#[deprecated(note = "use `render`; kept while installed configurations are rewritten")]
pub fn render_v1(document: &ConfigDocument) -> String {
```

## No temporal progress comments

Describe what the code is, never its planned evolution.

```rust
// BAD
// Local now, remote later.
// For now this handles one storage kind; more come later.

// GOOD
// TODO: SFTP storage kind
```

Only a bare greppable `// TODO` is allowed, and only when a future step must
be flagged. Anything unfinished, experimental or abandoned leaves nothing
behind at all. Delete it and stop.

## Beyond code comments: copy, reasoning and the size of a change

### No narrated reasoning

No self-talk in comments, doc comments, UI text or error messages. No "which
is why…", "the point is…", "so that nobody…", no em-dash asides restating the
sentence, and no justifying a design to the reader inline. Rationale goes in the design pages.

```text
# BAD, a UI hint narrating philosophy
"Files over 10 MB were found in this repository and added here for you, so
you do not have to work out which ones belong in LFS — nothing to type,
nothing to forget."

# GOOD, the fact alone
"Suggested from files over 10 MB."
```

### UI copy

UI copy is labels and short hints, one sentence, at most 15 words. No
paragraphs. Every word the window shows follows
[../design/ui_text.md](../design/ui_text.md).

UI copy and the messages people read are localised. Write them to be
translated: whole sentences, never assembled from fragments, and no idiom
that has to be explained. Documentation has its own rule, in
[../../doc-author/SKILL.md](../../doc-author/SKILL.md).

### Keep changes small and simple (KISS)

The smallest change that does the job. Do not restructure code you were not
asked to restructure, do not add a layer for a case nobody has, and do not
generalise something used once.
