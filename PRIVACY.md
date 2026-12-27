# Privacy / 隐私

Gluono is a program that runs on your own machines. It has no server of its own, and it sends nothing about you to its author.

胶子是运行在你自己机器上的程序。它没有自己的服务器，不向作者发送任何关于你的信息。

## What Gluono keeps / 胶子保存什么

| What | Where |
| --- | --- |
| Your sign-ins to GitHub and GitLab, and your storages' keys | `secrets.json` on your machine, readable by your account alone |
| The names and addresses of your sites, storages and repositories | `config.json` on your machine |
| Your large files | the storage you chose |

| 内容 | 位置 |
| --- | --- |
| 你在 GitHub 和 GitLab 的登录，以及各个存储的密钥 | 本机的 `secrets.json`，只有你的账户能读 |
| 托管平台、存储和仓库的名称与地址 | 本机的 `config.json` |
| 你的大文件 | 你选的存储 |

**Export** makes one text encrypted with a passphrase you choose. It holds your sites and storages with their keys, and it goes where you put it.

**导出**生成一段用你选的口令加密的文字，里面是你的托管平台和存储，连同它们的密钥。这段文字放在哪里由你决定。

## What Gluono contacts / 胶子联系谁

Gluono contacts the sites you signed in to and the storages you added. **Check for updates** asks GitHub for Gluono's latest release when you select it, and sends nothing about you or your machine but Gluono's version. Gluono has no telemetry and no analytics.

胶子只联系你登录的托管平台和你添加的存储。你选择**检查更新**时，胶子向 GitHub 查询自己的最新版本，除了胶子的版本号，不发送任何关于你或你机器的信息。胶子没有遥测，也没有统计。

## Google user data / 谷歌用户数据

A Google Drive storage signs in to your Google account with one permission, `drive.file`. With it Gluono reaches the files and folders that Gluono itself made in your Drive, and no other file.

谷歌云盘存储用一项权限 `drive.file` 登录你的谷歌账户。有了它，胶子只能访问胶子自己在你云盘里建的文件和文件夹，别的文件都访问不到。

| Question | Answer |
| --- | --- |
| What Gluono reads | The e-mail address of the account, and the files and folders Gluono made. |
| What Gluono does with it | The e-mail address names the storage in the window and on the command line. The files are your repositories' Git LFS objects, which Gluono uploads, downloads, moves to the storage's trash and deletes as you ask. |
| Where it is stored | The e-mail address is in `config.json` and the sign-in's refresh token is in `secrets.json`, both on your machine. The objects stay in your Drive. |
| Who it is shared with | Nobody. Each request goes from your machine to Google. |

| 问题 | 回答 |
| --- | --- |
| 胶子读取什么 | 账户的邮箱地址，以及胶子自己建的文件和文件夹。 |
| 胶子拿它做什么 | 邮箱地址在窗口和命令行里用来标明这个存储。文件是你仓库的 Git LFS 对象，胶子按你的操作上传、下载、移进存储的回收站和删除。 |
| 存在哪里 | 邮箱地址在 `config.json` 里，登录的刷新令牌在 `secrets.json` 里，两个文件都在本机。对象留在你的云盘里。 |
| 分享给谁 | 不分享给任何人。每个请求都从你的机器直接发给谷歌。 |

Forgetting the storage in Gluono deletes the sign-in from your machine. Removing Gluono at <https://myaccount.google.com/permissions> ends its access to your account.

在胶子里**忘记**这个存储，会从本机删除这次登录。在 <https://myaccount.google.com/permissions> 移除 Gluono，会结束它对你账户的访问。

Gluono's use of information received from Google APIs adheres to the [Google API Services User Data Policy](https://developers.google.com/terms/api-services-user-data-policy), including the Limited Use requirements.

胶子对从谷歌 API 获得的信息的使用，遵守 [Google API Services User Data Policy](https://developers.google.com/terms/api-services-user-data-policy)，包括其中的 Limited Use 要求。

## Questions / 有疑问

Open an issue at <https://github.com/iffiX/gluono/issues>.

请在 <https://github.com/iffiX/gluono/issues> 开一个 issue。
