# The shape of each page

An outline is what a page holds, in order, before any prose exists. This file
holds the shape of every kind of page written in this repository. For each
kind it names who reads it, how it opens, what it holds, what it refuses, and
the checks a reviewer runs beyond `checklist.md`.

## Outline and finished page

| Stage | Holds | Reason |
| --- | --- | --- |
| Outline of a page | At most 10 very short lines that say what the page does. | The user reads outlines fast, and a long outline tires the reader before any prose exists. |
| Finished page | As much as the reader needs to act from the page alone. A how-to says where to go, what to press or run and what to fill in. It says what appears next, how success looks and what to do when it fails. Its first sentence starts with the thing the title names and says what it is, or speaks to the reader as `you` or `你`. It is never a slogan, a question or a list of topics. | The outline's brevity does not carry over, and a page's first sentence is the first thing a technical reader judges it by. |

A finished page is connected prose. A list holds real steps or truly parallel
items, and an item is a whole sentence.

## README

Reader: someone on GitHub deciding in one screen whether to install. The README
and GitHub Releases are Gluono's whole distribution
([product.md](../core-code-author/design/general/product.md)), so the README is the
first page a reader opens. It opens with the product's name and what the
reader gets, in one line.

The README tells the product the way its author tells it to a person: what it is
in everyday words, then the trouble the reader has with what they use today,
then why this is the simple way out. A program's name, a mechanism or a
price list comes only where that reader would ask for it.

| Part | Holds | Budget |
| --- | --- | --- |
| Top | the icon, the name as the only H1, one line on what the reader gets, in the author's own words, the badges, a picture of the window | one screen |
| What it is | what the product is and who it is for, in everyday words; the two things the reader gets, one line each; the reader's trouble it removes; one picture. Never its programs or how they are built | one sentence, two lines, one sentence |
| Blocks | one per thing the reader gets: a heading, the text, one picture | three blocks, three lines of text each |
| Comparison | one line per claim, then a table against tools the reader knows, such as a site's own LFS, git-annex and DVC | ten rows |
| Install | the simplest case: one machine, the one-command install, one sign-in; the other ways folded | three steps |
| Licence | the licence | two lines |

Refuses: feature-by-feature detail and design rationale (the design pages have
them), roadmap or history, slogans in headings.
Checks: every claim shows in a picture or holds in the product as shipped; the
install block runs as pasted; a README written in two languages maps its
headings one to one.

### Sentence shapes for the opening

These shapes come from how comparable products introduce themselves inside their
docs. Each is used once, in words written for this product.

| Shape | Where it was seen | What it does |
| --- | --- | --- |
| A definition naming the category and where it runs | Coolify: "an open source, self-hostable platform for deploying and managing applications... on servers you control" | The reader places the product at once. |
| A short version that names the mechanism | Coolify: "connects to each server over SSH, prepares the server to run Docker workloads, and coordinates builds" | The reader learns what actually happens. |
| Components named, each with its job | NetBird: "four components" | Later sections can use the names. |
| Technology named | NetBird: WireGuard, Pion ICE, Coturn | A technical reader can judge the design. |
| What the product does and what stays with the reader | Coolify: "Coolify coordinates", "You remain responsible for" | The reader knows who answers for what. |

## The index, `AGENTS.md`

Reader: an agent, or a person, about to work in the repository with no other
context. Opens with what Gluono is and what it is written in.

Shape: the reading order first. One table lists the pages every agent reads
before any work, and one the pages read when a change touches them, each row a
link and what the page settles. The commands, the tree, and the conventions
most often got wrong follow, each convention with the link to its page.
`CLAUDE.md` is the one line `@AGENTS.md`.

Refuses: a rule it does not point to, and a second copy of a rule the
standard states.
Checks: every link resolves; every convention names its page; a rule that
changed is changed in `skills/` and only pointed at here.

## How-to guide

Reader: a person who has one goal and knows nothing else about the product,
such as the reader of the README's install section. Opens with what the page
is or with the first step, then the prerequisites; it does not open with the
state the reader has at the end.

Shape: a title naming the goal ("Add an S3 storage"); one procedure, or a few
under H3s in the order the reader performs them; options inside a step only
when the goal forks; a term the reader meets first is explained in one clause;
a reference table linked or, when short, placed after the procedure.

Refuses: explaining design, a recap.
Checks: each H3 is a step group; a fork is stated as a condition before its
instruction; a reader who knows nothing reaches the goal from the page alone.

## Reference (a table of commands, routes or codes)

Reader: a reader mid-task looking up one entry. Opens with a sentence naming the
program or the table's subject; the entries follow.

Shape mirrors the product: one row per subcommand, option, route or refusal
code, in the order the program lists them. Each row: name, what it does in
present tense, its arguments, its exit codes or refusal codes.

Refuses: procedures, why, opinion, examples longer than one command line.
Checks: the structure matches `--help` output; every row uses the same column
set; every code the program returns has a row; no sentence addresses "you".

## Design page (explanation)

Reader: an agent about to change code. Opens with a definition of the concept the
page is about.

Shape: the concept, the rule or the mechanism, the reason, the consequences, in
that order; a table where the content enumerates; each rule is a checkable
sentence with its reason in the same row.

Refuses: procedures, exhaustive option lists.
Checks: a reader can say afterwards why the thing is this way; every rule traces
to a consequence stated on the page; nothing describes a planned state.

## State notes (`tmp-docs/`)

Reader: the next agent, with no conversation history. Opens with the state of
the product as of the note: versions, what ships, what is open.

Shape: reference in form. One section per area; each line a present-tense fact
or an open item with who decides it. Superseded facts are removed, never
struck through or dated as history.

Refuses: narrative of how the state was reached, opinions, plans without an
owner, anything already in a design page (link to it instead).
Checks: every line still true today; no line duplicates a design page; a
fresh agent can act on each open item without asking what it means.
