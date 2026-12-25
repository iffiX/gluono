# Security / 安全

Gluono holds the keys of your storages and the token of your GitHub sign-in,
and it sets up git on every machine it runs on. A hole in Gluono is a hole in
each of those. Scan it as hard as you like, by hand or with any AI tool, and
report what you find privately.

Gluono 保管你的存储密钥和 GitHub 登录的令牌，还配置每台装了它的机器上的 git。
它的漏洞就是这些东西的漏洞。欢迎随意扫描，手工也好，用任何 AI 工具也好，发现
问题请私下报告。

## Reporting / 怎么报告

Report at
[github.com/iffiX/gluono/security/advisories/new](https://github.com/iffiX/gluono/security/advisories/new).
Do not open a public issue, and keep the details to yourself until the fix is
released.

在 [github.com/iffiX/gluono/security/advisories/new](https://github.com/iffiX/gluono/security/advisories/new)
私下报告。不要开公开的 issue，修复发布之前不要公开细节。

A report holds / 报告里写：

1. The part and the version: the service, the command line, git's credential helper, the window or the install script. `gluono --version` prints the version. / 哪个部件、哪个版本：服务、命令行、git credential helper、窗口或安装脚本。`gluono --version` 显示版本。
1. What an attacker needs: another account on the machine, a program under your account, a web page you open, or access to your storage or your repository. / 攻击者需要什么：本机的另一个账户、你的账户下运行的程序、你打开的网页，或者你的存储、你的仓库的访问权限。
1. How to reproduce it: steps, or a lab that runs on its own. / 怎么复现：步骤，或者能独立运行的实验环境。
1. The impact, and a CVSS score if you have one. / 影响，有的话附 CVSS 分数。
1. A suggested fix, if you have one. / 建议的修法，有的话。
1. How to credit you, and whether an AI tool helped; either is welcome. / 怎么署名，以及是否用了 AI 工具；用不用都欢迎。

## What happens next / 之后怎么处理

1. Within 3 days: a reply that the report arrived. / 3 天内：回复已收到。
1. Within 7 days: whether it holds, and its severity. / 7 天内：确认是否属实，以及严重程度。
1. Once it holds, a public issue names its internal number (`GSEC-<year>-<n>`), its severity and the release expected to fix it, and nothing else. / 确认后，开一个公开 issue，只写内部编号（`GSEC-<年>-<序号>`）、严重程度和预计修复的版本，不写任何细节。
1. The fix ships in the next release, or in a patch release when the severity is high. The reporter is asked to check the fix before it ships. / 修复跟下一个版本发布；严重的单独出补丁版。发布前请报告人验证修复。
1. On the day the fix ships, the advisory is published with the details, a CVE is requested through GitHub, the reporter is credited, and the issue links to the advisory. / 修复发布当天公开安全公告和细节，通过 GitHub 申请 CVE，为报告人署名，issue 里链接到公告。

## Known limitations / 已知限制

The macOS and Windows packages have no developer's signature. The macOS
programs are signed ad hoc, with no certificate. The install commands check
each package against the release's `SHA256SUMS`, and that file comes from the
same GitHub release as the package.

Tokens and keys are in `secrets.json`, which your account alone can read:
mode 600 on Linux and macOS, and on Windows an access list that names your
account alone. Gluono uses no system keychain. Any program that runs under
your account can read the file, and with the machine key in it, call your
service. Such a program already reads every file of your account, so this
gives it nothing more. A report that a program of your own account reads your
keys or calls your service is treated as this limitation.

The service listens on `127.0.0.1`. Every route but its version and the
window's page files takes only requests that hold your machine key. While your account's service is stopped, a program of another
account on the machine can listen on your account's port. git-lfs then sends
that program your machine key, as it does to any program at that address that
asks for a password. With the key, that program can call your service once it
runs again. Your service runs while your account has a session, so this needs
your git to run while the service is stopped, as in a cron job with no
session.

macOS 和 Windows 的安装包没有开发者签名。macOS 的程序只有临时签名（ad hoc），
没有证书。安装命令用发布里的 `SHA256SUMS` 校验每个安装包，而这个文件和安装包
来自同一个 GitHub 发布。

令牌和密钥存在 `secrets.json` 里，只有你的账户能读：Linux 和 macOS 上权限是
600，Windows 上访问列表里只有你的账户。Gluono 不用系统的钥匙串。你的账户下运行
的任何程序都能读这个文件，再用里面的机器密钥调用你的服务。这样的程序本来就能读
你账户的所有文件，所以它并没有多得到什么。有人报告说本人账户下的程序能读到本人
的密钥、能调用本人的服务，按这一条限制处理。

服务只监听 `127.0.0.1`。除了版本号和窗口页面的文件，每个接口只接受带着你的机器
密钥的请求。你的账户的服务停着的时
候，本机另一个账户的程序可以监听你的账户的端口。这时 git-lfs 会把你的机器密钥
发给它，因为 git-lfs 对这个地址上任何要求密码的程序都这样做。拿到密钥后，等你的
服务再运行起来，那个程序就能调用它。你的账户有会话时服务就在运行，所以只有服务
停着、你的 git 还在运行时才会发生，比如没有会话时运行的定时任务。

## Supported versions / 支持的版本

Only the latest release is fixed. Every release installs over the one before
it in place.

只修最新版本。每个版本都能直接装在上一版上，原地升级。
