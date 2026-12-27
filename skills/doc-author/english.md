# English register

An English page here reads as a native technical writer's page, in the register
the Google, Microsoft, GitHub and GitLab guides describe. Nothing in it is a
rendering of a Chinese sentence.

## Authorities

| Guide | What it settles here |
| --- | --- |
| Google developer style | present tense, second person, conditions before instructions, no future features |
| Microsoft style | the step shape, verbs first, brevity, sentence-case headings |
| GitHub docs style | procedure order, placeholders, alerts, code blocks, link text |
| GitLab word list | the banned words and their reasons, no em dash |
| Diátaxis | which sentences belong to which kind of page |
| vale-ai-tells | the named sentence shapes that mark machine prose |
| humanizer:humanizer (upstream `blader/humanizer`) | one pass over the whole page after drafting; it removes padding and never swaps a term for an everyday word; where it differs from this page, the stricter rule holds |

## Voice

| Rule | Reason |
| --- | --- |
| Present tense; `will` only for an event at a stated later moment. | The page describes standing behaviour, and a future promise ages. |
| Second person for the reader; a reference entry addresses nobody and states facts. | Person drifting between pages has no principle behind it. |
| The writer is absent: no `we`, `us`, `let's`, `I`. | The writer is not beside the reader. |
| Active voice, with the acting component named. | Passive hides which component acts. |
| An instruction is an imperative sentence. `You can` states an option only. `You should` never appears; a requirement says `must`, an option says `can`. | `should` leaves the reader asking what happens if not. |
| At most 25 words and two clauses per sentence; at most four sentences per paragraph. | Longer sentences hide the verb; longer paragraphs hide the point. |
| Sentence-case headings, no end punctuation, no bold inside. | Headings are scanned in a sidebar. |

## The step shape

A procedure is an ordered list introduced by one line ending in a colon, with
its prerequisites stated before the list, never inside a step.

| Inside one step | Rule |
| --- | --- |
| Order | optional marker, then condition or location, then the action, then the result |
| Marker | `Optional:` at the start when the step can be skipped |
| Condition or location | first, as a short clause: `In **Add storage**,` or `If the storage kind is MinIO,` |
| Action | one imperative verb, one action; a menu path is `**A** > **B**` |
| Result | only when success and failure look alike to the reader; in the same paragraph as the action |
| Form | a complete sentence with a period; markup `1.` on every item |
| Count | at most nine steps; a longer task splits at a heading |
| Single step | one bullet |

`Select` for anything on a screen; `run` for a command; `open` for a page or
file. `Click` and `navigate to` do not appear.

## Placeholders, code and output

| Item | Rule |
| --- | --- |
| Placeholder | `<kebab-case>` inside a code span or block; the sentence before its first use says what replaces it |
| Placeholder in prose | never; the sentence names the thing (`the storage's name`) |
| Code block | opens with a language tag (`bash`, `json`, `text`); no `$` prompt |
| Output | its own `text` block after the command block; long output cut with `...` on its own line |
| Inline code | commands, flags, file paths, config keys, codes, values the reader types |
| UI label | bold, exactly as the interface shows it |
| Refusal code | in inline code, quoted exactly; a one-clause gloss after it once |

## Banned words

| Word | Reason | Use instead |
| --- | --- | --- |
| simply, simple, easy, easily, just, obviously | tells a stuck reader they are slow | delete |
| please | a step is not a request | delete |
| note that, it is worth noting, keep in mind | announces instead of stating | delete the phrase, keep the fact |
| currently, at the moment, for now | dates the page | delete; the page is now |
| in order to | filler | `to` |
| utilize, leverage | formal register | `use` |
| via | vague preposition | `through`, `with`, `by` |
| e.g., i.e., etc. | abbreviations read badly aloud and in translation | `for example`, `that is`, list the items |
| once (as "after") | ambiguous with "one time" | `after`, `when` |
| may, might | reads as doubt | `can` for ability, `must` for a requirement |
| should | ambiguous between advice and requirement | `must`, or state the consequence |
| allow, enable (as "lets you") | passive framing of a feature | name what the reader does |
| above, below | breaks when content moves | `earlier`, `following`, or a link |
| and/or | ambiguous | `or`, or both cases spelled out |
| robust, seamless, powerful, comprehensive | unmeasured adjectives | the number, the list, or delete |
| delve, harness, embark, landscape, tapestry | machine vocabulary | plain verb or delete |

## Banned sentence shapes

Each name is a rule in vale-ai-tells. Recognise the shape, then rewrite the
whole sentence. A swapped word keeps the shape.

| Shape | Recognise it by | Do instead |
| --- | --- | --- |
| Counted lead-in | "three things", "two ways", then a list | drop the count; the list shows its length |
| Contrastive pivot | "not X, but Y", "rather than X", "X, not Y" | state Y; X was never proposed |
| Negated fact | "no configuration is required", "needs no database", "never leaves" | state what is present, or delete |
| Stacked absence | "No X. No Y. No Z." | one sentence with the positive fact |
| Anthropomorphism | the daemon waits, wants, decides, refuses, answers | the verb it performs: returns, rejects with code, exits |
| Graded mechanism | "brittle", "benign", "smart" on a component | the measurable property |
| Trailing participle | ", making every read a miss", ", ensuring consistency" | a second sentence with its own subject, or delete |
| Shell noun copula | "The problem is that", "The point is" | state the fact as the sentence |
| Label and explain | "The takeaway: always test." | a sentence with a verb |
| Announcement heading | "What you'll learn", "Overview of this page" | a heading naming the content |
| List introduction | "Here's a breakdown", "Below you'll find" | the introducing line names the list's subject and ends in a colon |
| Hedge stack | "could potentially", "may possibly", "it's important to note" | one modal or none |
| Formal transition | "Moreover", "Furthermore", "Additionally" at sentence start | delete; order the sentences instead |
| Sequencing marker | "Firstly", "Secondly", "Finally" | an ordered list, or plain sentences |
| Conclusion marker | "In conclusion", "Ultimately", "In short" | delete the paragraph |
| Rhetorical self-answer | "The catch? ..." , "Why? Because" | state the fact |
| Verb tricolon | "build, test, and deploy" as the default rhythm | the actual number of items |
| Mic drop | "It matters." "Full stop." | delete |
| Figurative verb | mints, rides, travels, lives, owns, carries, earns, lands, surfaces, fires, clears, ships (for a release), wires, stands (for exists), hands out, spins up, lights up, bakes in | generates, is sent, is in, has, includes, returns, appears, is released, exists, gives |
| Unbaselined comparison | "significantly faster", "much lower" | the number, or delete the adverb |
| Self reference | "as mentioned above", "as we'll see", "this page explains" | a link, or delete |

Over-correction is its own tell. A rewrite subtracts and sharpens; it adds no
first person, no invented numbers, and no manufactured stakes. Sentences of
varied length stay.

## Anti-patterns

A page here is technical documentation. The reader wants to know what a thing
is and how to use it. Each row is a failure to look for in a draft.

| Anti-pattern | Bad | Do instead |
| --- | --- | --- |
| Headless opening: the first sentence under the title has no subject | "Keep large files in a storage of your own, and push as usual." | Start with the thing the title names and say what it is, or speak to `you`: "Gluono is a program that sets up git to put a repository's large files in a storage you chose." |
| Topic list as an opening | "How the service, the credential helper and git-lfs fit together, and where an upload goes." | State the content: "git-lfs sends each batch request to the service on `127.0.0.1`, and the service returns one action per object." |
| Question as a hook | "Already have an R2 bucket? Add it in one step." | A condition: "If you have an R2 bucket, you can add it as an S3 storage." |
| Causative definition | "A clean turns obsolete objects into free space." | `X is`, in one sentence: "A clean is the move of a repository's obsolete LFS objects from its storage into the storage's trash." |
| Parallel items packed into a paragraph | "An object a ref reaches is in use. An object only an older commit holds is obsolete." | Name the kinds in the introducing line, then one bullet each. |
| Talking to nobody: the page discusses itself | "The design fits in one sentence." "This page walks through each step." | Delete; state the fact, and use `you` when the reader acts. |
| Living object: a machine does what only a person can | "This machine must first install git-lfs." | The person is the subject: "Install git-lfs on this machine." A program does only what it performs. |
| Everyday word for a term | "The service recognises git by the key in the request." | The term the field uses, from the following table: "The service authenticates the request with the machine key." |
| One-word answer | "Nothing." | A full sentence with the mechanism: "A request with a wrong machine key returns 403 on every route but `/api/version`." |
| Advertising a third party | "Ten free gigabytes and no egress fees: R2 is the storage to pick." | What it is and how Gluono uses it: "R2 is Cloudflare's object storage with an S3 API, and Gluono reaches it as the S3 kind." A free quota goes in a small table after the opening, with its reading date and no selling point. |
| Sales tone | "Every repository at a glance, no clicking around." | What the page shows and how to reach it: "**Repositories** lists each site's repositories, each with its LFS state." |
| Stating a date, when the page describes the product as it is now | "These results were measured on 2026-10-26." | Delete the date: "The measured results are:" Only a table surveying vendors states a reading date. |
| Naming who decided, when, or in which round of the work | "The owner chose the thin line on 2026-12-24." "Found in round 24." | Delete the name, the date and the round, and state the reason: "A thin line is the same on every system." Where a rule says who is asked, write `the user`. |
| A detail of a real machine or a real person in an example | "`ssh` to the build host `ws-07` as its owner", a home path, a lab address | A made-up person `iris`, the account `sample-account`, `127.0.0.1` or an address of a range reserved for documentation. |
| A feeling as a condition | "Changed your mind?" | "If you no longer need it" |
| `Same as above` in a table | "Same as above" | Write the content in full. |
| Definition with a sales tail | "MinIO is an object storage with an S3 API that you run yourself, no cloud bill." | End the definition at the period. The next fact is its own sentence, addressed to `you`. |
| One thing under several names | "Pick a bucket for the repository, and the storage then holds its files." | One name per thing, the name the interface shows: "Pick a storage for the repository." |
| Dangling reference: it, that side, the other end | "When the other side rejects it, the rows turn grey." | Name the noun: "When the site rejects the token, the window greys that site's rows." |
| Misplaced subject | "Trashed objects keep their date." | The acting component is the subject: "A list of the trash returns `stored_at`, the moment each object entered it." |
| Empty lead-in | "The states go like this." | Name the subject in a line ending in a colon: "Each state means:" |
| Colloquial heading | "What's different", "Later", "Try it", "Careful" | A heading naming the content: "Differences", "Maintenance", "Verify the storage", "Risks". |
| Guessing at a cause | "Most likely the sign-in expired." | "The usual cause is an expired sign-in." |
| Assuming where the reader is | "The rest stays on your side." | Name the thing: "The rest stays in the repository's local folder." |
| Answering half the question | A question about two storage kinds, answered for one. | Answer every part. |

### Terms

Prose uses the right-hand word. A label quoted from the interface stays bold and
exact, whatever this table says.

| Do not write | Write |
| --- | --- |
| lock, secret (for a key) | key, access key, machine key |
| recognise, tell | verify, authenticate |
| touch, get at, reach (for data) | access, read, write |
| guard, watch (a port) | listen on |
| door | port, endpoint |
| dial | connect to |
| stuff, materials | the named thing, such as an access key or a token |
| bucket, host, remote (for a storage, a site, a repository) | storage, site, repository, as [product.md](../core-code-author/design/general/product.md) fixes them |
| says, reads (for a status) | shows |
| comes back | returns, restores |
| by itself (of a program) | automatically |
| one copy (of a running program) | one instance |
| sealed | encrypted |
| tick | select |

## Sentence patterns

Each is an example, fits the situation named, and appears at most once per
page. Reuse the shape and none of the words.

| Example | Fits |
| --- | --- |
| `gluono repo lfs clean --dry-run` prints what a clean moves and moves nothing. | the first line of a reference entry |
| After you sign in to GitHub, its repositories appear on **Repositories**, and every following step happens there. | the opening of a how-to guide (each page writes its own; never this sentence on two pages) |
| Before you start, the storage must be reachable from this machine. | a prerequisite line above a procedure |
| In **Configure LFS**, select **Commit**. | a step inside the interface |
| If the repository has no local folder, skip this step. | a conditional step |
| Select **Commit**. The commit stays in the local clone until you push it. | a step whose result is invisible until stated |
| You can set the language in **Settings** or in `config.json`. | stating an option, the one use of `you can` |
| The service rejects the upload with `upload_hash_mismatch` when its SHA-256 differs from its oid. | a cause line, with an example code |
| A storage is one configured place for LFS objects: a name, a kind, the kind's address and its key. | a definition in reference or explanation |
| Gluono keeps `config.json` as the one source of truth so that a deinit removes exactly the lines a render names. | a design page stating a rule with its reason |
