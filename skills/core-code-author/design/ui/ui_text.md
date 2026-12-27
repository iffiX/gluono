# The words the window says

The window's words are every string a person reads on Gluono's page: page
and card titles, field names, hints, switch lines, buttons, state words and
the wording of a code. A string here has one line, read at a glance next to
the thing it names, and every rule on this page follows from that budget.
Prose in `skills/` follows [doc-author](../../../doc-author/SKILL.md).

## Names

The names of Gluono's things are fixed in
[product.md](../general/product.md), "Names that are fixed", in English and in Chinese.
Every string uses them, one name per thing, spelled one way everywhere.
Beside that table:

| Rule | Reason |
| --- | --- |
| A thing's name is the field's technical term, as a noun: **跟踪规则**, **存储桶**, **提交说明**. | The person meets the same term in git, in LFS and at the storage's provider. |
| A program's own name is kept: **git credential helper**, never 凭据助手; **git**, **git-lfs**. | The person reads git's own name in git's own output and documents. |
| A storage provider's field is named as that provider's console names it: **Access Key ID** and **Secret Access Key** for R2, **keyID** and **applicationKey** for B2, **SecretId** and **SecretKey** for COS. | The person copies the value from that console, under that name. |
| An SFTP storage's fields are named as `ssh`'s configuration names them: **主机**, **用户**, **端口**, **路径** for `Host`, `User`, `Port` and the directory, then **密码**, or **密钥文件** and **口令** for `IdentityFile` and its passphrase. | The person copies the values from their `~/.ssh/config` and their server. |
| A Google Drive storage's fields are named as Drive names them: **账户** and **文件夹**. | The person finds the folder in Drive under that name. |

## Controls

| Control | Shape | Example |
| --- | --- | --- |
| Title of a page, card, block or dialog | a noun | **仓库详情**, **跟踪规则**, **清理过时对象** |
| Field name | a noun | **存储桶**, **提交说明** |
| Button | a verb, or the verb and its object | **克隆**, **配置 LFS**, **移入回收站** |
| Hint under a field | what the field takes or a consequence the person decides on, one line | **提交后不能更改**, **在浏览器打开的页面里输入**, **替换 .lfsconfig 中的 LFS 服务器 `{address}`** |
| Switch line | what is true while it is on | **同名的托管平台和存储换成导出里的**, **git 使用此登录** |
| Disabled reason | why, in one line, in place of a switch's line or on the row's reason line | **没有过时对象**, **`{names}` 正在使用** |
| State word | the state, one or two words | **已连接**, **无法连接**, **等待授权**, **未使用 LFS** |
| Warning line | what an action needs before it works, one line | **推送工作流文件要重新登录** |
| A dialog's opening lines | the state, then the dialog's action as a question, a line each | **此账户的 git 尚未使用 Gluono。** **同意执行以下变更来初始化 Gluono 吗？** |

An English switch line has one shape, `Whether <what is true while it is
on>.`, and never describes the off position. Each language follows its own
typographic guide, so a Chinese line takes the shape the Chinese guide gives
it. A button says what pressing it does, and one page never uses one
word for two different actions.

## Rules for every string

| Rule | Reason |
| --- | --- |
| A string states what is, never why the code does it. | Rationale belongs in the design pages, and the person came to a control. |
| A page adds no explanatory hint, lists nothing a person cannot act on, and softens no state. | States and actions are clean-cut, and a line that explains or soothes comes between the person and the control. |
| A state is a state word. While something is under way, the control that asked shows it is busy, and its row is the answer when it ends. | The person sees what is happening where they pressed. |
| No em dash inside a sentence; a comma or a full stop does the work. | The dash is the strongest sign of machine-written text. |

Numbers and units are half-width, with a space between them: `12 个文件`,
`2.6 GB`, `30 天`.

## Sentences deleted on sight

| Shape | What replaces it |
| --- | --- |
| A label with a clause about where or how | the label alone |
| A fact the person needs for no decision | nothing |
| A comment on the question itself | nothing |
| A description of the mechanism under the control | nothing, or the state the page can show |
| A reassurance or a nudge | nothing |

A line that says what a control does stays, cut to one sentence; a second
sentence stays only when it names a consequence the person decides on.

## Catalogs

Every word the page shows comes from a catalog, `gluono/frontend/locales/en.json`
or `gluono/frontend/locales/zh-CN.json`, one flat JSON object per language. The
tray and the window program's own screens take their words from the same
catalogs. Every word a terminal shows is English, from the command line's
one catalog `gluono/core/data/words/en.json`: the command line's output, and the
service's message in an LFS answer, which git-lfs prints. A key
names its place, as the page's words already do: `page.storages`,
`button.forget_armed`, `configure.storage_hint`, and `code.<code>` for a
code's wording.

| Rule | Reason |
| --- | --- |
| A value is a whole label or a whole sentence, with named placeholders: `{count} 个文件 · {size}`. Nothing is built by joining fragments. | A sentence joined from fragments has one language's word order fixed in it. |
| The service returns a code and its parameters, never a sentence, and the page words it from `code.<code>`. | A service that returns a sentence has made itself the translation, and no page can undo that. |
| Each language is written from its own guide, never translated sentence by sentence. | A translated sentence keeps the source language's order. |
