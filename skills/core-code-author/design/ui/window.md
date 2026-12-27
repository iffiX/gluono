# The window

The window is Gluono's one screen: a page of plain HTML, CSS and JavaScript
under `gluono/frontend/`, shown by the program `gluono_gui` on Tauri 2. The program
`gluono` serves the page and its API on `127.0.0.1`, at the account's port
([lfs.md](../repository/lfs.md), "Starting and stopping"). `demo/index.html`
opens the same page over sample data, and it is the approved reference: a
change to how the window looks is asked of the user first. The window opens at
440 by 760 pixels, one column taller than it is wide.

The colours, tokens and classes are in [visual.md](visual.md), and the
idioms and their timing in `ui_behavior.md`. The page's code follows
[javascript.md](../../coding_style/javascript.md).

## One state, pushed

| Rule | Reason |
| --- | --- |
| The service holds one state document, and the page draws from it and from nothing else. | Two sources of truth drift, and the page then shows a state the service is not in. |
| Every change to the document reaches the page whole. The page keeps no remembered presses, no guessed outcomes and no timer but an armed button's 5 s. | A guess on the page outlives the fact it was guessed from. |
| An action that starts a job writes the job into the document, and the document reaches the page before the action returns. | The person sees the in-progress form in the same frame as their press, and there is no gap for a second press. |
| A running job, and the code a row's last action ended in, are fields of the document on the thing they belong to. `DEMO_STATE` shows none. | A button reads its job, and a row its error line, from there and from nowhere else. |
| A storage's key and a site's token are in no field of the document. | A key the window is given is write-only ([ui_behavior.md](ui_behavior.md), "Keys"). |

The page reaches the service through one object, `window.gluono_bridge`, and
through nothing else. The page needs of it:

- `state()`, which returns the whole document;
- every new document, delivered to the page whole through
  `window.gluono_state(document)`;
- `ask(action, parameters)`, which asks the service for an action and
  returns the new document, the action's own answer for `export` and
  `import`, or a code;
- `pick_folder(start)`, which returns a folder the person picks, or
  `null`, from a dialog that opens at `start` when one is given: **克隆**
  gives the last clone's parent folder, **选择本地仓库** gives none;
- `pick_file()`, which returns a file the person picks, or `null`:
  **选择** beside an SFTP storage's **密钥文件** calls it;
- `open_url(url)`, which opens an address in the person's browser.

`gluono/frontend/bridge.js` builds the bridge over `window.gluono_host`, which the
window program gives, and the page names no transport.
`demo/demo_bridge.js` answers the same methods from sample data, and its
`DEMO_STATE` has the document's shape. The fields, the jobs, the actions and
the routes are in [state_document.md](state_document.md). Sizes are bytes. A
field the service adds keeps one name on both sides.

## The frame

| Rule | Reason |
| --- | --- |
| The head holds the page title at the left and the refresh button at the right, and nothing else but **‹ 返回** before the title of a details page. | The refresh button is the one control that acts on a whole page. |
| The refresh button is on **仓库** and **存储** and on their details pages, and absent on **设置**. | Refresh fetches what lies outside this machine, and Settings has nothing to fetch ("Refresh"). |
| The bar along the bottom lists the pages in one order: **仓库**, **存储**, **设置**. Each entry is its icon, then its name. | The window is 440 pixels wide ([window_program.md](window_program.md), "The window"), and a bar along the bottom leaves the cards the whole width. |
| The open page's entry is in the accent, with a short accent line on the bar's top edge, and has no wash and no gradient. | The accent marks what is selected ([visual.md](visual.md)). |
| A details page is reached from its page alone, has no bar entry, and the bar marks the page it came from. | A page reached from several places is lost from each of them. |
| A page changes with no transition. | A fade adds time to every press and tells nothing. |
| A page's content is cards with a 16 px gutter, and a card is one concern. | A page then reads as its cards, one gutter apart, and each card's title names what it holds. |

## The row

A row is the unit the repositories and the storages are listed in:

| Position | Holds |
| --- | --- |
| Left | the status dot, coloured by the row's state |
| Line 1 | the title, in bold, with its badges after it: **公开** or **私有**, a storage's kind |
| Line 2 | the state line, muted |
| Line 3 | the mono line: a folder, an address |
| Line 4 | the faint reason line when a button is disabled, and the error line when the row's last action ended in a code |
| Under the body | the row's buttons, on a line of their own at the right, wrapping when one line is too narrow |

## The button rule

| Rule | Reason |
| --- | --- |
| A button that starts a job is that job's indicator until the job ends: a spinner, the in-progress word as its label, and disabled. | The person sees what is happening where they pressed. |
| A second request for a job that runs is dropped by the service and never returned to the page as a code. | The person is told nothing about a press the page did not let them make. |
| A button that cannot act in the current state is disabled, and the row's reason line says why in one sentence. | A grey button without a reason is a puzzle. |
| A repository row's buttons keep one order, **详情** first. A clone whose download of LFS files has not ended has **详情**, **继续下载**, **配置 LFS**. | The clone is not whole until its download ends, so the button that completes it comes before the one that configures it. |
| A button neither appears nor disappears with a transient state. A repository row has exactly the buttons "Repositories" names for its three states. | A moving target cannot be pressed. A clone whose download of LFS files has not ended stays so until the download ends, across a closed window and a restart. It is a state and not a transient one. |
| A failed action writes its code's wording on the row's error line. The line stays until the next press on that row or a refresh. | The person reads what failed where they pressed. |
| A running job survives a page switch, and its page shows it again when reopened. | The job runs in the service, and the page is a view of it. |
| A row's buttons go, left to right: **详情**, **配置 LFS**, the verbs, the red actions. | What shows and sets sits apart from what acts, and what removes sits at the end. |

Every button wears one of four looks:

| Look | For | Gluono's buttons |
| --- | --- | --- |
| Accent | a verb that does something | **克隆**, **继续下载**, **登录**, **打开浏览器**, **添加** (a storage), **提交**, **测试并添加**, **信任** (a host key), **初始化** (in its dialog) |
| Bordered | what shows or sets something, and a standalone action | **详情**, **配置 LFS**, **选择本地仓库**, **添加** (a pattern), **选择** (a key file), **信任新密钥**, **打开控制台**, **导出**, **导入**, **↻ 检查更新**, the refresh button |
| Borderless | a minor action beside a main one | **取消**, **退出** (in the init dialog) |
| Red | what removes | **清理**, **清空回收站**, **忘记**, **移入回收站**, **永久删除** |

One look means one thing on every page. A disabled button of any look is
drawn at 40% opacity, and nothing else is drawn grey but a block with
nothing to act on. **提交**, **测试并添加**, **信任** and **初始化** commit
their dialog and wear the glow.

## Dialogs

| Rule | Reason |
| --- | --- |
| A dialog covers the whole window over every other layer, and the page under it is blurred and takes no press. A dialog opened from a dialog lies over its parent, and Escape closes an open picker list, else the top dialog. | A dialog interrupts the person until they choose. |
| A dialog's title is the grey panel label over its rule, with what it acts on beside it in mono, in the same grey. A card's title is the bold card title. | A title that reads as a label leaves the eye on the form. |
| A dialog that commits a change lights its frame amber while it holds one. | A lit frame tells the person that **取消** drops something. |
| **取消** and the dialog's action sit at its bottom right, in that order. | One form idiom is one thing to learn. |
| A dialog never scrolls as a whole: its title and its buttons stay in view, and its body scrolls. | Two scrollbars, one inside the other, hide the buttons under the fold. |
| Every field of a form spans the full width of its row. | A field narrower than its row reads as unfinished. |

## Refresh

Refresh fetches what lies outside this machine, and each page fetches its
own:

| Page | A press on refresh |
| --- | --- |
| **仓库** and **仓库详情** | fetches each site's repository list again, and reads each local clone's `.lfsconfig` and `.gitattributes` again |
| **存储** and **存储详情** | checks again whether each storage answers, and lists its objects again to sum what they take |

While a refresh runs, the refresh button shows a spinner and is disabled.
The new document replaces the page when it arrives.

## The pages

### Repositories

**仓库** opens with a filter field, **按名称筛选**, which narrows the rows by
name and fetches nothing. One card per site follows: its label as the title,
its account beside it in mono, and one row per repository.

| Line | Shows |
| --- | --- |
| Dot | green while the repository uses LFS, its site's or a storage, grey while it uses none |
| Title | the name, the repository's path without the account's own namespace, as `atlas` or `acme-studio/renders/turntables`, and **公开** or **私有**. A long name is cut with an ellipsis and never wraps, and its whole text is the title of its line. |
| State line | the LFS state: **未使用 LFS**, **平台 LFS** or **存储 `{name}`** |
| Mono line | the local folder, or **未选择本地仓库** |

A row has one of three button sets, and the LFS state changes none:

| Local folder | Buttons |
| --- | --- |
| None | **选择本地仓库**, **克隆** |
| Chosen | **详情**, **配置 LFS** |
| Chosen, its download of LFS files not ended or running | **详情**, **继续下载**, **配置 LFS** |

**选择本地仓库** takes a folder that is a git clone whose remote is this
repository, and otherwise writes the reason on the row. **克隆** takes a
parent folder, which the service remembers from the last clone, and clones
over HTTPS with Gluono as git's credential helper. While it runs, its button
shows the progress, **正在克隆 62%**. The row then has its folder. While
git-lfs downloads the LFS files, **继续下载** shows **正在下载**, and the
download's measure is on the reason line, as for a configure. At its end the
row has the chosen-folder buttons. A download that stopped leaves the line
**LFS 文件未下载完** on the reason line and **继续下载** enabled, which
downloads the files the folder lacks. While the download runs, **配置 LFS**
is disabled, as during any job of the row.
While a configure runs, **配置 LFS** names its step, as **正在推送**, and a
step that moves objects puts its measure on the reason line:
**44% · 4040/8984 个对象 · 1.1 GB · 3 MB/s**.

No site card has a **登录** button. A site that needs a new sign-in shows
its line, and the person signs in again with the last card, **添加托管平台**.

A site whose sign-in expired, `state` `sign_in_expired`, shows the red line
**登录已失效** under its card's title row:

| Rule | Reason |
| --- | --- |
| The card's rows are one greyed block, the look of a block with nothing to act on, and none of their buttons takes a press. The line is the block's reason, and no row has a reason line. | One reason for every row of the site, said once. |
| The rows are the list the machine last read. A refresh leaves them as they are and sends no request for the site. The filter still narrows them. | The site refuses the token, and the last list still shows what the site holds. |
| A new sign-in brings the rows back and starts a refresh. | The end of a sign-in starts the refresh of every site ([state_document.md](state_document.md), "Jobs"). |
| A details page or a dialog of such a repository that is open when the sign-in ends stays open. The details page has no button, and the dialog's committing press is refused with `sign_in_expired` when it pushes. | A dialog interrupts the person until they choose ("Dialogs"), and a press that needs the site is refused with its code. |

A signed-in site whose sign-in lacks the workflow scope has
`is_workflow_scope_missing`. Its card shows the amber line
**推送工作流文件要重新登录** under the title row. A GitLab site never shows it:

| Rule | Reason |
| --- | --- |
| The rows stay live, and their buttons act as on any signed-in site. | The token works for every repository, and a push of a workflow file alone needs the new sign-in ([sites.md](../repository/sites.md), "A sign-in without the workflow scope"). |
| The line is a line of the card, nothing is greyed, and no row has a reason line for it. | One reason for the site, said once, and everything but a push of a workflow file still works. |
| A sign-in that ends with the scope removes the line. | The service composes the field from `config.json` after the sign-in. |

Every site card has git's switch at the right end of its title row, on
the line of the site's name and the account:
the page's slider, with its name **git 使用此登录** left of it in the muted
12 px of a field's label.

| Rule | Reason |
| --- | --- |
| The title row is the site's name, the account and the slider, on one line; the slider is its last item. | The title row keeps the switch in one place on every card. |
| The account is cut with an ellipsis first; the site's name, the slider and its name are never cut. | The account is the longest part, and its whole text is the title of its line. |
| A press asks `set_site_used_by_git` with the site's host and the switch turned over. The slider follows the document. | The switch is the service's, as every setting ([state_document.md](state_document.md)). |

The last card is **添加托管平台**: a **类型** picker of site kinds, GitHub
and GitLab, each with its host as the detail, and **登录** at the card's bottom right, which opens
the sign-in dialog. A sign-in to a host already listed replaces that site's
token and scopes, and adds no second card.

### Repository details

**仓库详情** is read only and has no button. Its cards, top to bottom:

1. **仓库**, with the repository's path on its site beside the title: **托管平台**,
   **本地仓库**, **存储**, one fact per row.
1. **占用**: **在用**, **过时**, **回收站**. A repository with no usage in the
   document has no such card.
1. **跟踪规则**: one row per pattern, its state line the count and the size
   of the current version's files it matches, or **没有匹配的文件**.

### Storages

**存储** is one card, with one row per storage and **添加存储** as its last
row.

| Line | Shows |
| --- | --- |
| Dot | green while the storage answers, red while it does not |
| Title | the name, and its kind as a badge |
| State line | **已连接** or **无法连接**, the size, **过时** and its size, **回收站** and its size, parted by ` · ` |
| Mono line | the address, a Google Drive storage's `<account>/<folder>` |
| Reason lines | **`{names}` 正在使用** while a repository with a local folder uses it, one name for each prefix; **没有过时对象** while **清理** is disabled, and **回收站是空的** while **清空回收站** is |
| Failure line | the code the storage's last check or job ended in, in red |

| Button | Look | Disabled while |
| --- | --- | --- |
| **详情** | bordered | never |
| **清理** | red | the storage holds no obsolete object |
| **清空回收站** | red | the storage's trash holds nothing |
| **忘记** | red, pressed twice ([ui_behavior.md](ui_behavior.md)) | a repository with a local folder on this machine uses the storage |

An SFTP storage whose host shows another key, the failure
`ssh_host_key_changed`, shows **信任新密钥** in place of **清理** and
**清空回收站**, pressed twice ([ui_behavior.md](ui_behavior.md)). The failure
line names the host and the new key's fingerprint, and the second press,
**再按一次信任**, makes the storage accept that key from then on.

A Google Drive storage whose sign-in ended, the failure
`drive_sign_in_expired`, shows **登录** in accent in place of **清理** and
**清空回收站**. It opens the sign-in dialog over the storage's name, and a
sign-in that names the storage's account writes its new key and removes the
failure. Nothing signs in again unasked: Google refused the key, and
the person's browser alone can grant a new one.

**忘记** removes the storage's configuration and key from this machine
alone, and the storage's objects stay. **清理** opens the clean dialog over
every repository in the storage, and **清空回收站** opens the dialog that
empties its trash. The **添加存储** row has a grey dot, the
kinds it takes as its state line, and **添加**, which opens the add storage
dialog.

### Storage details

**存储详情** is read only. Its first card is **存储**, with the storage's name
beside the title: **类型**, **地址**, **状态** and **对象**.

One card per repository in the storage follows, titled **仓库** with
its prefix beside it. It shows **在用**, **过时** and **回收站**, then
a chart of the files, which a repository with no local folder lacks:

- the tabs **按规则** and **按文件**, **按规则** first;
- the legend, **在用** and **过时**;
- one bar per pattern or file, largest first, its name and total on one
  line and the bar under it, in use first and obsolete after;
- on hover, the in-use size and the obsolete versions' count and size.

### Settings

**设置** has three cards, the read-only ones first:

1. **关于**, in two groups under a small label. **Gluono**: **版本**,
   **服务** (the state and the address), **配置目录**. **Git**: **git**,
   **git-lfs**, **git credential helper**.
1. **更新**: the row **这台机器** with the version, then **上次检查** with
   the moment of the last check, once there is one. **新版本** follows with
   the newer version, a link to its release, once a check found one. One
   state line under them holds the check's failure, or
   **这台机器已经是最新版本** when the check found nothing newer.
   **↻ 检查更新** is at the card's bottom right.
1. **设置**: the **语言** picker, the **主题** picker (**跟随系统**, **深色**,
   **浅色**), the **登录时启动** switch, whose name is the grey label every
   field has, and **导出与导入** with its line and **导出** and **导入**.

The rewrite of a site's SSH addresses to HTTPS has no switch.

## The dialogs

### Init

**初始化** opens over the page at each document of an account that is not
set up ([git_setup.md](../general/git_setup.md), "The plan") while no init runs and
the dialog is not open. Its body holds two lines in the faint
reason text, each sentence on its own line: **此账户的 git 尚未使用 Gluono。**
and **同意执行以下变更来初始化 Gluono 吗？** One block per place of the plan
follows, in the plan's order: the place as the block's title on a
`.path_line`, then its lines in mono, a removed line red after `-` and an
added line green after `+`, each on a faint wash of its colour. A long line
wraps. A new file shows every line as a `+` line. Its buttons are **退出**
and **初始化**, which commits the dialog and wears the glow.

| Rule | Reason |
| --- | --- |
| **退出** ends the window program, as the tray's **Quit** does ([window_program.md](window_program.md), "The host"), and the service runs on. Nothing else closes the dialog: it has no **取消**, and Escape leaves it open. | An account that is not set up does not use Gluono: git reaches no service, and no page of the window works. |
| The dialog follows every document. It shows the plan of the document, and closes once the document's account is set up. A later document of an account that is not set up, after a `gluono deinit` in a terminal, opens it again. | The plan is the service's ([state_document.md](state_document.md), "Actions"). |
| **初始化** starts the job `init`, and shows it while it runs. A job that ends in a code shows the code's line in the dialog. | A button is its job's indicator ("The button rule"). |
| A program git setup needs that does not run is named with `code.program_unavailable`, and **初始化** is disabled. | The window cannot type an administrator's password into a package manager, and `gluono init` in a terminal installs it. |
| The frame does not light amber. | The dialog holds no draft of the person's. |

### Sign in

**登录**, over the site kind's name, or over the storage's name for a
Google Drive storage signed in again, shows **验证码** with the site's one-time
code in large mono, the hint **在浏览器打开的页面里输入**, and an amber dot with
**等待授权**. Its buttons are **取消** and **打开浏览器**. The person types the
code into the site's own page, and the service receives the token from the
site.

### Configure LFS

**配置 LFS**, over the local folder, has three blocks:

| Block | Shows |
| --- | --- |
| **存储** | a picker of **平台 LFS** and each storage, its kind as the detail. For an unconfigured repository the person picks one, under the hint **提交后不能更改**. A configured repository's picker is disabled on its storage, under **已提交，不能更改**. While an unconfigured repository has a storage picked, amber lines follow the hint. Each of the document's `lfs_settings` gives **从本地仓库的 git 配置中删除 `{key}` = `{value}`**, and its `lfs_server` gives **替换 .lfsconfig 中的 LFS 服务器 `{address}`**. While a storage is picked, or the repository is on one, a repository whose `is_site_lfs_check_on` is true gets the amber line **关闭此项目在 `{site}` 上的 LFS**, `{site}` the site's label ([configure.md](../repository/configure.md), "Turning off a GitLab project's LFS"). |
| **跟踪规则** | **大于 10 MB 的文件有 `{count}` 种扩展名，已加入** when the scan found any, else **符合规则的文件由 LFS 保存**. Each pattern is a chip with ×, a suggested one with its count and size; **没有规则** while there is none. A field, `*.psd 或 assets/**`, and **添加** add one. |
| **提交** | **文件**, the files the plan writes; **提交说明**, filled with a message the person can edit; the switch **转换已有文件**, on; the switch **提交后推送**, off. When the repository's `is_gluono_identity` is true, the line **git 未设置姓名和邮箱，本次提交使用 Gluono <gluono@noreply.invalid>** follows in amber, its name and email from `machine.commit_name` and `machine.commit_email`. When the repository's `leftover_index_lock` is set, the line **删除中断的配置留下的 git 锁 `{file}`** follows **文件** in amber. When its `leftover_files` is not empty, the line **上次配置被中断，本次会先还原这些文件：`{files}`** follows in amber. Either line lets **提交** take a press with no other change. |

The **跟踪规则** block of a repository with LFS and of one without is one
block:

| Rule | Reason |
| --- | --- |
| The chips are every tracked pattern of the document's `patterns`, then each suggested pattern, all on one line that wraps. | The person sees in one place what LFS takes and what it is offered. |
| A pattern of another attributes file than the top folder's `.gitattributes` is labelled with its folder, as `*.psd (design/)`, or with `.git/info/attributes`. Its chip has its ×, as every chip has. | The label tells where the line is, and a removal edits that file ([configure.md](../repository/configure.md), "The plan"). |
| A repository with LFS gets the suggestion a repository without one gets, with the same line above the chips. | The window and `gluono repo lfs set` suggest the same patterns for one folder ([configure.md](../repository/configure.md), "The suggestion"). |
| A suggested pattern removed with its × writes nothing. | A suggestion is tracked only once it is committed. |
| A repository whose tracked patterns have nothing on the site's LFS is **未使用 LFS**. Its chips start with those patterns, and its **存储** picker takes any choice. | It has no LFS until a storage or the site's LFS holds its objects ([sites.md](../repository/sites.md), "The LFS state"). |

An unconfigured repository commits `.lfsconfig` and `.gitattributes`. A
configured one writes `.gitattributes` when a pattern was added or one of
its own removed. It also writes the file of each pattern of another
attributes file removed. **文件** lists them, `.lfsconfig` first and the
others in git's order of the attributes files. `.git/info/attributes` is written and committed by no commit. With
nothing to write, the **提交** block stays in its place, greyed, and
**提交** is disabled. When the repository's `is_push_due` is also true, the
switch **提交后推送** alone can be pressed in the greyed block, and **提交**
is enabled while the switch is on: the press makes no commit and pushes the
branch. The message starts as
`LFS: track <patterns> in <storage>`, or `LFS: untrack <patterns>` when
patterns only go.

### Add storage

**添加存储** has three blocks: **类型**, **连接**, **名称**.

**类型** is a picker of the kinds in this order, each with its domain as the
detail: Cloudflare R2, Amazon S3, Backblaze B2, 腾讯云 COS, 阿里云 OSS, MinIO,
通用 S3, a rule, then **目录**, **SFTP** and **Google Drive**.

**连接** shows the fields of the kind picked, named as its own console names
them, and **打开控制台** at the block's top right where the kind has a console:

| Kind | Fields | Console |
| --- | --- | --- |
| Cloudflare R2 | **账户 ID**, **存储桶**, **Access Key ID**, **Secret Access Key** | yes |
| Amazon S3 | **区域**, **存储桶**, **Access Key ID**, **Secret Access Key** | yes |
| Backblaze B2 | **区域**, **存储桶**, **keyID**, **applicationKey** | yes |
| 腾讯云 COS | **地域**, **存储桶**, **SecretId**, **SecretKey** | yes |
| 阿里云 OSS | **地域**, **存储桶**, **AccessKey ID**, **AccessKey Secret** | yes |
| MinIO | the endpoint, **存储桶**, **Access Key**, **Secret Key** | no |
| 通用 S3 | the endpoint, **区域**, **存储桶**, **Access Key ID**, **Secret Access Key**, the switch **路径风格地址** | no |
| **目录** | **路径** | no |
| **SFTP** | **主机**, **用户**, **端口**, **路径**, **登录方式**, then **密码**, or **密钥文件** with **选择** and **口令** | no |
| **Google Drive** | **账户** with **登录**, then **文件夹**, `Gluono` when empty | no |

The block's last line is **地址**, the address the fields compose, its label
over it and the address breaking after a slash. A part between two slashes
wider than the line breaks at any character. SFTP's address is
`sftp://<user>@<host>:<port><path>`, the user and the port left out when
their fields are empty. **登录方式** is a picker of **密码** and **密钥**, and
the fields under it follow the method: **密码** a secret field, **密钥** a
path field with **选择** at its right, which opens the system's file dialog,
and **口令**, a secret field left empty for a key with no passphrase. The
key file is read when the person presses **测试并添加**, and the storage keeps
its text. Google Drive's **账户** is the sign-in block of a site inside the
field: **登录** starts the sign-in, then **验证码**, the wait and
**打开浏览器** follow under the label, and a sign-in that ends shows the
account it named in place of them. **测试并添加** is disabled until then.
Its address is `<account>/<folder>`. Closing the dialog drops the sign-in
the service holds. R2 takes a pair of S3 keys,
never a Cloudflare API token: a token that manages an account is too
dangerous, and the account is not always the person's own.

**名称** is last, its default `<kind>-<bucket>` from the kind's short name,
`sftp-<host>` for SFTP, or `drive-<the account's part before its @>` for
Google Drive,
with the hint **写入每个仓库的 .lfsconfig，每台机器上必须相同**. The buttons
are **取消** and **测试并添加**.

When the SFTP host shows a key that `~/.ssh/known_hosts` does not hold, the
same dialog turns to a second step: one block **主机密钥** with **主机**,
**类型** and **指纹** as facts, and the buttons **取消**, which goes back to
the fields, and **信任**, which tests and adds again with that fingerprint
trusted. A refusal of the add shows as the dialog's answer line under the
blocks, as for the other kinds.

### Clean

**清理过时对象**, over the storage's name, lists what moves to the trash:
one block per repository holding obsolete objects, titled
`{account}/{name}` on one line and cut at the end. Each file is a row: its
path on one line as a `.path_line`, `×N` for its versions that move, and
their size at the right. A row opens and closes on a press, and
the caret at its left shows which. Every row is closed when the dialog
opens, and a keyboard reaches and presses a row as any button. An open
file shows one line per version that moves, newest commit first: the short
id of the commit `gluono repo lfs versions` names it by, that commit's time
in the form of **上次检查**, and the version's size, all three in mono.
**合计** and the total follow, then the line
**标签和分支最新提交用到的对象不在其中。30 天后从回收站删除。** Its buttons
are **取消** and **移入回收站**, which is red.

When nothing can move, the dialog shows the line
**没有能移入回收站的过时对象** in place of the list, and **移入回收站** is
disabled.

| Rule | Reason |
| --- | --- |
| The list holds what this press moves. | A dialog that showed a total of 0 gave no reason. The person reads what the press does. |
| A file names its versions by commit and time, and draws no chart. | The commit is what the person knows a version by, and `gluono repo lfs versions` names it the same way. |

### Empty trash

**清空回收站**, over the storage's name, first reads the trash, with the
spinner the clean dialog shows while it plans. Then one block per
repository of the trash follows, titled `{account}/{name}` on one line and
cut at the end. A repository
with a local folder on this machine lists its files as the clean dialog
does, each opening to its versions. A repository with no local folder here
shows **`{count}` 个对象** and their size. **合计** and the total follow,
then the line **删除后不能恢复。** Its buttons are **取消** and
**永久删除**, which is red. With nothing in the trash, the dialog shows the
line **回收站是空的** in place of the list, and **永久删除** is disabled.

| Rule | Reason |
| --- | --- |
| **永久删除** deletes on one press. The dialog is the confirmation. | The dialog asks the question once. The two-press confirmation is for a button with no dialog. |
| **永久删除** deletes the objects the dialog listed and no other. One that entered the trash again after the reading stays ([cleaning.md](../storage/cleaning.md), "The trash and the purge"). | The person confirmed the list they read. |
| The deletion is a job of the storage, as a clean is. **清空回收站** on the row is its indicator, and a failure writes its code on the row. | A running job survives a page switch ("The button rule"). |

### Export

**导出** has one block: **口令**, with the strength at the field's top right,
its grade (**太短**, **太单一**, **弱**, **一般**, **较好**, **很强**) and a
bar in red, amber, the accent or green. Under the field is the hint
**至少 8 个字符，含小写字母、大写字母和数字**, or in its place the first part
the passphrase still lacks. **再输一次** follows, with **两次输入不一致** under
it while the two differ. Its buttons are **取消** and **导出**, which is
enabled once the passphrase passes the rule and the two are equal, and
shows **正在导出** while the service encrypts.

The answer replaces the block: **导出的文字**, the armored text in mono and
read-only, then the line **`{sites}` 个托管平台、`{storages}` 个存储，带令牌和密钥**
and **复制**, which turns **已复制**. Its one button is **关闭**. The
passphrase is cleared from the dialog when the answer arrives. The rule and
the strength are [export.md](../general/export.md), "The passphrase's rule".

### Import

**导入** has three blocks: **导出的文字**, a text field in mono; **口令**; and
the switch **替换已有的** with the line **同名的托管平台和存储换成导出里的**,
off. Its buttons are **取消** and **导入**, which is enabled once both fields
hold text, and shows **正在导入** while the service imports. A refusal is
one red line over the buttons.

The answer replaces the blocks: **已添加**, **已替换** and **已跳过**, each
present when it holds something, list each site as **托管平台** and
`{host} · {account}` and each storage as **存储** and its name. One red line
**连不上存储 `{name}`** follows for each storage that failed its check, which
stays imported. Its one button is **关闭**.
