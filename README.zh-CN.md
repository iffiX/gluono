<div align="center">

<img src="images/icons/gluono.svg" width="128" alt="胶子" />

# 胶子

**强大又灵活的 Git LFS，存储由你选**

大文件存进你自己的 S3 存储，比如 Cloudflare R2、Amazon S3、Backblaze B2，也可以存进你的 NAS、用 SSH 连接的服务器，或者你的谷歌云盘。存到哪里由你定，git 照常用。

[English](README.md) · **简体中文**

[![许可证 MIT](https://img.shields.io/badge/%E8%AE%B8%E5%8F%AF%E8%AF%81-MIT-0a0e14?labelColor=0a0e14&color=22d3ee)](LICENSE)
[![版本](https://img.shields.io/github/v/release/iffiX/gluono?label=%E7%89%88%E6%9C%AC&labelColor=0a0e14&color=22d3ee)](https://github.com/iffiX/gluono/releases)
[![系统](https://img.shields.io/badge/%E7%B3%BB%E7%BB%9F-Linux%20%C2%B7%20macOS%20%C2%B7%20Windows-0a0e14?labelColor=0a0e14&color=a78bfa)](https://github.com/iffiX/gluono/releases/latest)
[![LINUX DO](https://img.shields.io/badge/LINUX%20DO-%E8%AE%A8%E8%AE%BA-0a0e14?labelColor=0a0e14&color=ffb003&logo=data%3Aimage%2Fsvg%2Bxml%3Bbase64%2CPHN2ZyB3aWR0aD0iMTIwIiBoZWlnaHQ9IjEyMCIgdmlld0JveD0iMCAwIDEyMCAxMjAiIHhtbG5zPSJodHRwOi8vd3d3LnczLm9yZy8yMDAwL3N2ZyI%2BPGNsaXBQYXRoIGlkPSJhIj48Y2lyY2xlIGN4PSI2MCIgY3k9IjYwIiByPSI0NyIvPjwvY2xpcFBhdGg%2BPGNpcmNsZSBmaWxsPSIjZjBmMGYwIiBjeD0iNjAiIGN5PSI2MCIgcj0iNTAiLz48cmVjdCBmaWxsPSIjMWMxYzFlIiBjbGlwLXBhdGg9InVybCgjYSkiIHg9IjEwIiB5PSIxMCIgd2lkdGg9IjEwMCIgaGVpZ2h0PSIzMCIvPjxyZWN0IGZpbGw9IiNmMGYwZjAiIGNsaXAtcGF0aD0idXJsKCNhKSIgeD0iMTAiIHk9IjQwIiB3aWR0aD0iMTAwIiBoZWlnaHQ9IjQwIi8%2BPHJlY3QgZmlsbD0iI2ZmYjAwMyIgY2xpcC1wYXRoPSJ1cmwoI2EpIiB4PSIxMCIgeT0iODAiIHdpZHRoPSIxMDAiIGhlaWdodD0iMzAiLz48L3N2Zz4%3D)](https://linux.do)
[![CI](https://img.shields.io/github/actions/workflow/status/iffiX/gluono/ci.yml?branch=main&label=CI&labelColor=0a0e14)](https://github.com/iffiX/gluono/actions/workflows/ci.yml)

**[下载](https://github.com/iffiX/gluono/releases/latest)**

</div>

## 胶子是什么

胶子（Gluono）是存储由你选的 Git LFS，给在 git 里存大文件的人用，比如 3D 场景、贴图、视频和模型权重。

- **只用 git**：你照常运行 `git add`、`git commit` 和 `git push`，胶子不增加日常命令。
- **你的存储**：云端的 S3 存储，比如 Cloudflare R2、Amazon S3、Backblaze B2，你的 NAS，用 SSH 连接的服务器，或者你谷歌云盘里的一个文件夹。费用按存储自己的价格算，云端 S3 存储每 GB 每月几美分。胶子本身免费。

**一条命令安装，运行在你自己的机器上，不用租服务器，胶子也没有要注册的账号。**

存 Blender 场景的仓库，提交几次就会超过 GitHub 免费的 10 GiB LFS 额度，旧版本 GitHub 也一直保留。用胶子，这些文件存进你的存储，旧版本何时清理由你决定。

<img src="images/readme/app_screens_zh.webp" width="100%" alt="红白小狼胶子站在圆台上，旁边是软件的三个窗口：仓库、存储和存储详情" />

## 配置 git

安装命令通过系统的包管理器安装缺少的 git 和 git-lfs。你在浏览器里用一次性验证码登录 GitHub 或 GitLab，之后这个账户的每个仓库，git 都使用这次登录。关掉托管平台卡片上的开关**git 使用此登录**，或者运行 `gluono repo site git github.com off`，这个平台就交给你自己的 SSH 密钥和凭据助手。

胶子还把托管平台的 SSH 地址改写成 HTTPS。没有 SSH 密钥的机器也能使用 `git@github.com:` 或 `git@gitlab.com:` 开头的地址。

## 大文件

在窗口里，在仓库那一行选择**配置 LFS**，选一个存储，再填跟踪规则，比如 `*.blend` 或 `assets/**`。胶子在你的本地克隆里提交 `.lfsconfig` 和 `.gitattributes`，提交说明可以修改。这次提交之后，`git push` 把每个大文件发到你的存储，你在另一台机器上运行 `git clone` 时从存储取回。

已经提交过的文件由第二个提交转换，转换的是它们当前的版本。之前的提交保持原样。

存储的类型如下：

| 类型 | 存储 |
| --- | --- |
| S3 | Cloudflare R2、Amazon S3、Backblaze B2、腾讯云 COS、阿里云 OSS、MinIO，以及其他提供 S3 接口的服务 |
| 目录 | 磁盘上的一个文件夹，或者挂载好的 NAS |
| SFTP | 服务器或 NAS 上的一个文件夹，用密码或密钥登录 |
| 谷歌云盘 | 你谷歌云盘里的一个文件夹，用一次性验证码登录 |

<img src="images/readme/warehouse_hall.webp" width="100%" alt="胶子在红色仓库里抛接大文件；轨道从两个 git 仓库经过他，通往 S3、R2、B2、NAS、SSH 和共享文件夹" />

## 清理

Git LFS 完整保存文件的每个版本，所以每次修改都会让存储变大。**清理**列出过时的对象和它们的总大小，再把它们移到存储的回收站。过时的对象是只有旧提交指向的对象。

回收站把每个对象保留 30 天，然后删除。`gluono repo lfs restore` 把一个对象移回原处。分支末端或标签指向的对象是在用的对象，清理不移动它们。

## 其他功能

- **导出与导入**：**导出**用一个口令把托管平台和存储加密成一段文字，令牌和密钥也在里面。**导入**把它们添加到另一台机器。
- **一台机器多个账户**：每个账户运行自己的服务，托管平台、存储和密钥各属于各的账户。
- **没有桌面的机器**：`gluono` 一个程序就是服务和全部命令行。登录时命令行显示验证码，你在任意设备的浏览器里输入。
- **平台 LFS**：对象已经存在托管平台自带 LFS 里的仓库继续用它。胶子显示它的状态，不改动它。
- **先显示计划再改动**：会改动机器或存储的命令先显示计划，读到 `y` 才执行。`--dry-run` 只显示计划。

## 对比

- **只用 git**：从修改到推送，用的都是 git 自己的命令。编辑器和 AI 编程工具照旧运行同样的 git 命令。
- **你的存储**：每个仓库的存储由你选，费用按存储自己的价格算。
- **标准格式**：大文件是 Git LFS 对象，在仓库里各对应一个指针文件，和任何 LFS 相同。
- **能清理**：旧版本进回收站，30 天后删除。

| | 胶子 | git 加 GitHub 自带的 LFS | git-annex | DVC |
| --- | --- | --- | --- | --- |
| 命令 | ✅ 只有 git 的 | ✅ 只有 git 的 | ❌ 另一套做法：`git annex add`，再同步，文件变成指向 `.git/annex` 的链接 | ❌ 在 git 上再加一层：`dvc add`、`dvc push`，每个数据文件配一个 `.dvc` 文件 |
| 存储和价格 | ✅ 你自己的任意存储：云端 S3 存储、NAS、文件夹、用 SSH 连接的服务器或谷歌云盘，价格是存储自己的。添加一次，每个仓库从列表里选。换到另一台机器时，复制一段**导出**用你的口令加密的文字 | ❌ 只能用 GitHub 的：前 10 GiB 免费，之后每 GiB 每月 $0.07 | ❌ 能用你自己的存储，但要手动配置：每个克隆都要用命令启用一个 special remote | ❌ 能用你自己的存储，但要手动配置：每个仓库用命令写入一个 remote，每台机器再配一次密钥 |
| 上传和下载 | ✅ 限制是存储自己的 | ❌ Free 和 Pro 单个文件最大 2 GB；每月下载前 10 GiB 免费，之后每 GiB $0.0875 | ✅ 限制是存储自己的 | ✅ 限制是存储自己的 |
| 托管平台和编辑器 | ✅ 标准的 LFS 指针，GitHub、GitLab 和编辑器本来就能读 | ✅ 标准的 LFS 指针 | ❌ GitHub 和 GitLab 都不存放 annex 的文件，每个工具都要安装 git-annex，Windows 版有已知问题 | ❌ 托管平台上只有 `.dvc` 文件，每个工具都要安装 DVC 并运行 `dvc pull` |
| 旧版本 | ✅ **清理**，回收站保留 30 天 | ❌ 一直保留，删除仓库再重建才会清除 | ❌ `git annex dropunused` 直接删除，没有回收站 | ❌ `dvc gc` 直接删除，没有回收站 |

GitHub 的价格和限制读取于 2026-12-23，来自 [GitHub 价格计算器](https://github.com/pricing/calculator)和 GitHub 的页面 [About Git Large File Storage](https://docs.github.com/en/repositories/working-with-files/managing-large-files/about-git-large-file-storage)。

## 安装

打开终端，粘贴你的系统对应的那一行。脚本下载适合这台机器的安装包，用发布里的 `SHA256SUMS` 校验，然后安装。第一次打开窗口或运行 `gluono` 命令时，胶子列出让这个账户的 git 使用胶子、启动这个账户的服务所要做的改动，并要求先执行这些改动，执行之前胶子不做别的事。加上 `sh -s -- --yes` 时，脚本在安装时就执行这些改动。

Linux 和 macOS：

```bash
curl -fsSL https://github.com/iffiX/gluono/releases/latest/download/install.sh | sh
```

Windows，在 PowerShell 里：

```powershell
irm https://github.com/iffiX/gluono/releases/latest/download/install.ps1 | iex
```

安装之后，从程序列表打开窗口，或者运行 `gluono gui`：

1. 登录 GitHub 或 GitLab。选择**登录**，或者运行 `gluono repo site add github` 或 `gluono repo site add gitlab`，然后在平台的页面输入一次性验证码。
1. 添加存储。在**存储**页选择**添加**，或者运行 `gluono storage add`。胶子先写入、读取并删除一个测试对象，然后保存这个存储。
1. 配置仓库。在仓库那一行选择**配置 LFS**，或者在仓库的文件夹里运行 `gluono repo lfs set`。然后用 `git push` 推送。

<details>
<summary><b>用命令行完成同样的步骤</b></summary>

以 R2 存储为例。把 `<account-id>` 换成 Cloudflare 控制台里的账户 ID，把 `<bucket>` 和 `<key-id>` 换成存储桶和 API 令牌的密钥 ID。`gluono storage add` 读取密钥时不回显。

```bash
gluono repo site add github
gluono storage add --kind s3 --provider r2 --account <account-id> --bucket <bucket> --access-key-id <key-id> --name r2-main
```

然后在仓库的文件夹里选择存储和跟踪规则：

```bash
gluono repo lfs set --storage r2-main --track '*.blend' --push
```

`gluono storage add --help` 列出其他存储的选项。

</details>

<details>
<summary><b>各系统安装的内容</b></summary>

| 系统 | 安装包 | 你得到的 | 管理员密码 |
| --- | --- | --- | --- |
| 有桌面的 Ubuntu 22.04 及更新版本、Debian 12 及更新版本 | deb，通过 `apt-get` | 窗口、托盘、登录时启动的服务 | 一次 |
| 有桌面的当前版 Fedora | rpm，通过 `dnf` | 窗口、托盘、登录时启动的服务 | 一次 |
| 其他 x86_64 或 aarch64 的 Linux，以及服务器 | 只有 `gluono`，在 `~/.local/bin` | 命令行；有 systemd 时服务在登录时启动 | 缺少 git 或 git-lfs 时一次 |
| macOS | `/Applications` 里的 `Gluono.app`，和 `/usr/local/bin` 里的 `gluono` | 窗口、托盘、登录时启动的服务 | 一次 |
| Windows | MSI，安装给整台机器：程序在 `C:\Program Files\Gluono`，开始菜单和系统的 `Path` 里各有一项 | 窗口、托盘、登录时启动的服务 | 一次 |

deb、rpm、macOS 的应用和 Windows 的 MSI 在一台机器上只安装一次。这台机器的其他账户各自运行 `gluono init` 完成配置，不需要管理员密码。

</details>

<details>
<summary><b>没有桌面的机器</b></summary>

如果 Linux 机器上有图形会话在运行，或者能启动图形会话，脚本就把它当作有桌面的机器。要在有桌面的机器上只安装 `gluono`，加上 `--headless`：

```bash
curl -fsSL https://github.com/iffiX/gluono/releases/latest/download/install.sh | sh -s -- --headless
```

有 systemd 时，只要你的账户有一个会话，服务就在运行。SSH 登录是会话，留在后台的 tmux 也是。定时任务这类没有会话的任务要用到服务时，你要先运行一次 `loginctl enable-linger`。

在没有 systemd 的 Linux 上，比如 Alpine 或容器，安装时服务启动一次。机器重启之后，你要运行 `gluono serve`。

</details>

<details>
<summary><b>在浏览器里下载的安装包</b></summary>

macOS 和 Windows 的安装包没有开发者签名。安装命令不经过浏览器下载，系统不显示以下提示。在浏览器里下载的安装包，打开时系统会显示这些提示，中文系统显示对应的中文：

- macOS，第一次打开 Gluono 时：系统显示 **"Gluono" Not Opened**，选择 **Done**。打开 **System Settings** > **Privacy & Security**，找到 **"Gluono" was blocked to protect your Mac**，选择 **Allow Anyway**。再次打开 Gluono，选择 **Open Anyway**。
- Windows，打开 MSI 时：SmartScreen 显示 **Windows protected your PC**，选择 **More info**，再选择 **Run anyway**。接着是 MSI 的安装向导，然后 Windows 显示一次管理员确认。

手动打开的安装包只安装程序，不配置 git，也不设置登录时启动。第一次打开窗口时，窗口列出初始化这个账户要做的改动，点**初始化**就会完成配置。在终端里运行 `gluono init` 效果相同。

</details>

<details>
<summary><b>卸载</b></summary>

运行安装命令并加上 `--uninstall`。脚本先显示 `gluono deinit` 要从 git 配置里删除的内容，读到 `y` 之后删除胶子写入的行、服务和安装包。

```bash
curl -fsSL https://github.com/iffiX/gluono/releases/latest/download/install.sh | sh -s -- --uninstall
```

```powershell
& ([scriptblock]::Create((irm https://github.com/iffiX/gluono/releases/latest/download/install.ps1))) --uninstall
```

卸载保留 `config.json`、`secrets.json`、git 和 git-lfs，以后再安装时，托管平台和存储都还在。如果你要手动删除安装包，先运行卸载，这样 git 的配置里就没有指向已删除程序的行。

deb、rpm、macOS 的应用和 Windows 的 MSI 是整台机器共用的，卸载时一起删除。如果这台机器的其他账户也在使用胶子，每个账户都要先运行 `gluono deinit`。

</details>

## 常见问题

<details>
<summary><b>没有安装胶子的机器</b></summary>

配置过的仓库，`.lfsconfig` 里写的是读取它的那台机器上 `127.0.0.1` 的胶子服务。有 git-lfs 而没有胶子服务的机器能克隆提交，`git clone` 在检出第一个大文件时失败。

要在这样的机器上克隆，并让每个大文件保持为指针，设置 `GIT_LFS_SKIP_SMUDGE`：

```bash
GIT_LFS_SKIP_SMUDGE=1 git clone https://github.com/<account>/<repository>.git
```

`<account>` 和 `<repository>` 是仓库在 GitHub 上的账户名和仓库名。GitLab 上用项目的路径，比如 `<group>/<project>`。

</details>

<details>
<summary><b>你的另一台机器</b></summary>

安装胶子，登录托管平台，再用相同的名称添加同一个存储。然后在仓库那一行选择**克隆**，或者运行 `gluono repo clone`，参数是 `<account>/<repository>` 形式的仓库。直接运行 `git clone` 也可以。

仓库的 `.lfsconfig` 记录的是存储的名称，所以克隆这个仓库的每台机器都要有同名的存储。在第一台机器上**导出**，在第二台机器上**导入**，托管平台和存储就会连同名称和密钥一起添加好。

</details>

<details>
<summary><b>令牌和密钥的存放位置</b></summary>

| 内容 | Linux | macOS | Windows |
| --- | --- | --- | --- |
| `config.json`：托管平台、存储、本地仓库 | `~/.config/gluono` | `~/Library/Application Support/Gluono` | `%APPDATA%\Gluono` |
| `secrets.json`：托管平台的令牌、存储的密钥，以及 git 向服务验证身份用的机器密钥。只有你的账户能读 | `~/.config/gluono` | `~/Library/Application Support/Gluono` | `%APPDATA%\Gluono` |
| 服务的日志 | `~/.local/state/gluono` | `~/Library/Logs/Gluono` | `%LOCALAPPDATA%\Gluono\state` |

大文件本身在你的存储里，每个仓库的文件在 `<account>/<repository>` 之下。

</details>

<details>
<summary><b>已经使用平台 LFS 的仓库</b></summary>

这样的仓库保持不变。托管平台自带的 LFS 里有它的对象时，窗口把它显示为**平台 LFS**，胶子不改动它。有跟踪规则、对象却从没传到平台 LFS 的仓库显示为**未使用 LFS**，可以选存储。

</details>

<details>
<summary><b>为什么胶子关掉了我 GitLab 项目的 LFS？</b></summary>

项目自己的 LFS 开着时，GitLab 会拒绝推送它的 LFS 里没有对应文件的 LFS 指针。项目选择存储时，计划里会显示**关闭此项目在 GitLab 上的 LFS**，你确认后胶子才关闭它。胶子从不把它打开。

</details>

<details>
<summary><b>从 0.1.0 升级后推送工作流文件</b></summary>

如果令牌没有 `workflow` 权限，GitHub 拒绝新增或修改 `.github/workflows/` 下文件的推送。胶子 0.1.0 的登录只有 `repo` 权限，推送这类文件时 GitHub 返回 `refusing to allow an OAuth App to create or update workflow`。胶子 0.1.1 及以后版本的登录同时有这两个权限。

升级之后，你要重新登录一次 GitHub：在**仓库**页的**添加托管平台**卡片上选择**登录**，或者运行 `gluono repo site add github`。新的令牌会替换旧的令牌。重新登录之前，GitHub 卡片上显示**推送工作流文件要重新登录**，`gluono repo site list` 也显示这一行，推送其他文件照常进行。

</details>

<details>
<summary><b>和 git-annex、DVC 的区别</b></summary>

git-annex 是另一套做法：它有自己的命令，文件变成指向 `.git/annex` 的链接。DVC 在 git 的命令之外再加一套命令，每个数据文件还配一个 `.dvc` 文件。胶子是换了存储的标准 Git LFS，命令是 git 的，指针文件就是 git-lfs 原本写的那种。

</details>

## 致谢

胶子建立在这些项目之上：

- [Git LFS](https://git-lfs.com)：传输协议，以及 git 运行的客户端
- [Tauri](https://tauri.app)：窗口和托盘
- [age](https://age-encryption.org)：导出所用的加密格式

## 报告问题和许愿

胶子保管着你的存储密钥和托管平台的登录，一个人查不完所有问题，欢迎用任何 AI 工具猛猛地扫描这个仓库。

- 安全问题：[私下报告](https://github.com/iffiX/gluono/security/advisories/new)，不要开公开的 issue，处理流程见 [SECURITY.md](SECURITY.md)。非常感谢每一位私下报告的人。
- 其他问题：[问题反馈](https://github.com/iffiX/gluono/issues/new?template=bug_report.yml)
- 许愿：[想让胶子做的事](https://github.com/iffiX/gluono/issues/new?template=feature_request.yml)

## 粒子系列 ｜ 基础设施管理

<table>
<tr>
<td width="50%"><img src="images/readme/series_neutrino.webp" width="100%" alt="小狼靠着霓虹地球，拉下墨镜眨眼" /><br /><img src="images/readme/series_neutrino_icon.svg" width="40" align="left" hspace="10" alt="" /><a href="https://github.com/iffiX/neutrino"><b>微子</b></a><br />网络访问与应用部署</td>
<td width="50%"><img src="images/readme/series_gluono.webp" width="100%" alt="红色小狼站在存储转盘旁，转盘上是 git、S3、R2、B2、NAS、SSH 和分享" /><br /><img src="images/icons/gluono.svg" width="40" align="left" hspace="10" alt="" /><a href="https://github.com/iffiX/gluono"><b>胶子</b></a><br />大文件存储与版本控制</td>
</tr>
</table>

<div align="center">

**让创造重新变得有趣。**

少花点时间维护环境。<br/>
多花点时间，做当初让你搭起这套环境的事。

</div>

## 许可证

胶子使用 [MIT](LICENSE) 许可证分发。作者 Muhan Li / iffiX。 <!-- gitleaks:allow -->
