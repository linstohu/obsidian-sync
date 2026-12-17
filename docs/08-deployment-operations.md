# 08 · 部署与运维

> **这篇讲什么**：怎么把 obsync 部署起来、怎么配置、怎么更新和备份。
> **谁该读**：部署者。第一次部署按 §2.3 一步步做即可，其他小节需要时再查。
> **遇到问题**：先按现象查 [10 · 常见问题](10-faq.md)。

**命令的约定**：除特别说明外，本文的服务端命令都在仓库的 `deploy/` 目录中执行（`cd <仓库>/deploy`）：

- `docker compose ...` 不带 `-f`：这样 `compose.override.yaml` 会自动合并（§6.1）。用 `-f deploy/compose.yaml` 指定文件时，override 会被悄悄忽略。
- obsync 自己的命令写成 `./obsync <命令>`：`deploy/obsync` 脚本在运行中的 obsync 容器里执行它，等同于 `docker compose exec obsync obsync <命令>`（§4）。

**第一次部署的最短路径**：

1. 读 §1，确定设备和浏览器从哪里访问 obsync。
2. 按 §2.3 从源码构建并启动，大约 20 分钟。
3. 用控制台添加设备，在 LiveSync 里填入连接信息（[10 §3–§5](10-faq.md)）。

## 1. 网络约定

**一句话**：obsync 只说 HTTP，HTTPS、域名、反向代理、VPN 都由你自己提供。你只需要保证三个端口的可达范围符合下表。

| 端口 | 用途 | 你需要保证 |
|---|---|---|
| 8080 | 同步面（LiveSync 设备连这里） | 设备可以访问；对外开放时在前面提供 TLS |
| 8081 | 管理面（浏览器打开控制台） | 与 `admin.access` 一致：`private` 时只让指定网络访问；`public` 时通过 TLS 代理对外开放 |
| 5984 | CouchDB | **不映射到宿主机，不对任何网络开放**，只在容器内部网络中可达 |

> 移动端（iOS / Android）的 LiveSync 只能连接 HTTPS。只要有手机要同步，8080 前面就必须有 HTTPS 反向代理。

### 1.1 常见部署方式

找到和你最接近的一种，照着填配置。三种方式的区别只在于管理入口（8081）怎么开放。

**A. 云主机，管理入口不公开**（推荐：控制台只能通过 SSH 隧道打开）

```
互联网 ──443──▶ 你的 TLS 代理 ──▶ obsync:8080
管理员 ──ssh -L 8081:127.0.0.1:8081──▶ obsync:8081（只绑定 127.0.0.1）
admin.access = "private"，allowed_cidrs = ["127.0.0.1/32", "172.31.253.1/32"]
```

为什么要写 `172.31.253.1`：使用参考 compose 时，连到宿主机 `127.0.0.1:8081` 的请求由 Docker 转发进容器，obsync 看到的来源是 compose 网络的网关 `172.31.253.1`，而不是 `127.0.0.1`。不加它，连接会被直接关闭，浏览器只显示“无法连接”。8081 只绑定宿主机的 127.0.0.1，所以加入网关地址不会让外部可达（8081 发布到所有网卡时不再成立，见 §3.2）。直接在宿主机上运行 obsync（不经 Docker）时只需要 `127.0.0.1/32`。

**B. 云主机，管理入口公开**（从任何网络都能打开控制台，只靠管理员密码保护）

```
互联网 ──443──▶ 你的 TLS 代理 ──┬─ sync.example.com  ──▶ obsync:8080
                               └─ admin.example.com ──▶ obsync:8081
admin.access = "public"，public_url = "https://admin.example.com"，trusted_proxies = [代理地址]
```

**C. 家庭服务器 / 内网**（局域网里的设备直接访问）

```
局域网设备 ──▶ obsync:8080
局域网浏览器 ──▶ obsync:8081
admin.access = "private"，allowed_cidrs = ["192.168.1.0/24"]
```

方式 C 下，8081 需要发布到局域网网卡上，做法见 §6.1 的“本地修改 compose”。经 VPN 或组网工具访问也属于 C，`allowed_cidrs` 填 VPN 分配给设备的网段。

**D. 经 HTTPS 代理或隧道访问，但只给自己的设备用**（例如家用网关、组网工具提供的 HTTPS 域名）

```
自己的设备 ──443──▶ 代理 / 隧道 ──┬─ sync 域名  ──▶ obsync:8080
                                 └─ admin 域名 ──▶ obsync:8081
admin.access = "private"，trusted_proxies = [代理地址]，allowed_cidrs = [代理转发的客户端网段]，public_url = "https://admin 域名"
```

代理在另一台机器上时，8081 同样要发布到网卡上（§6.1）。`allowed_cidrs` 填的是代理在 `X-Forwarded-For` 中报告的客户端地址，不确定时按 §3.2 的“先观察再填写”确定。

**不想手填**：在 `deploy/` 目录执行 `./init.sh`，回答几个问题，它按上面的方式生成 `config.toml`，需要时一并生成 `compose.override.yaml`（§4.2）。

## 2. 安装

部署者只需要决定两件事：

1. **设备访问同步服务的地址**：写进 `sync.public_url`，见 [10 §1.3](10-faq.md)。
2. **管理入口的开放方式**：写进 `admin.access`，见 §1.1。

其余机密（CouchDB 管理员密码、主密钥、初始管理员密码）全部在首次启动时自动生成。

> **当前状态**：发布流程已就绪（§2.5），第一个版本发布之前，请按 **§2.3 从源码部署**。发布之后用发布的镜像安装，不需要源码，也不需要在本机编译：
>
> ```sh
> mkdir obsync && cd obsync
> base=https://github.com/linstohu/obsync/releases/latest/download
> for f in compose.yaml config.example.toml obsync init.sh backup.sh restore.sh; do
>   curl -fsSLO "$base/$f"
> done
> chmod +x obsync init.sh backup.sh restore.sh
> ./init.sh                      # 回答问题生成 config.toml（§4.2）；或 cp config.example.toml config.toml 后手动修改
> docker compose up -d
> docker compose logs obsync     # 首次启动时显示一次初始管理员密码
> ```
>
> 这个目录与源码中的 `deploy/` 用法相同，本文其余部分的命令都在其中执行。

### 2.1 首次启动时自动生成的内容

**一句话**：第一次启动时，obsync 会自动生成下面三样东西，你不需要事先准备。它们都存放在数据卷里，之后的启动直接读取。

| 内容 | 默认位置 | 规则 |
|---|---|---|
| CouchDB 管理员密码 | `/secrets/couchdb_admin_password`（共享卷） | 文件不存在时生成 32 字节随机数（URL 安全 Base64）。CouchDB 容器从同一个卷读取 |
| 主密钥 | `/data/master_key` | 文件不存在**且控制存储从未记录过主密钥**时生成 32 字节随机数（标准 Base64）。控制存储已经记录过主密钥而文件缺失时**拒绝启动**，绝不生成替代密钥 |
| 初始管理员 | 控制存储 | 控制存储中没有任何管理员时创建，见下文 |

生成的文件权限为 `0600`，所在目录为 `0700`；生成是排他的（`O_EXCL`），并发启动不会互相覆盖。

> **主密钥丢了会怎样**：已有的存储账号密码无法解密，obsync 拒绝启动。所以备份数据时一定要连主密钥一起备份（§7）。

**初始管理员**：

- 用户名取 `OBSYNC_ADMIN_USERNAME`，默认 `admin`。
- 部署者设定了 `OBSYNC_ADMIN_PASSWORD` 或 `OBSYNC_ADMIN_PASSWORD_FILE`（二者只能设其一）：按密码策略检查后使用，不满足策略则拒绝启动。
- 没有设定：生成一个 20 位的易输入密码（如 `k7m2q-x9tfa-3hwze-p4nrb`，约 99 bit 熵），**只在首次启动时向标准错误输出显示一次**（不经过结构化日志），并要求首次登录时修改。用 `docker compose logs obsync` 查看。
- 已经存在管理员时，上述环境变量被忽略并告警，建议从环境中移除。

主密钥和 CouchDB 管理员密码也可以由部署者预先放置（例如指向 `/run/secrets/...`），此时 obsync 只读取不生成。主密钥文件的格式是 32 字节的标准 Base64（可用 `openssl rand -base64 32` 生成）。

### 2.2 参考 `compose.yaml`

参考部署是仓库里的 `deploy/compose.yaml`。一般不需要修改它；需要调整时用 override 文件（§6.1）。它做了这些事：

- **两个服务**：`obsync`（镜像由仓库根目录的 `Dockerfile` 构建）与官方 `couchdb:3.5`。
- **CouchDB 不发布任何端口**，只在 `backend` 网络上被 obsync 访问。
- **启动顺序**：obsync 必须先于 CouchDB 启动，因为它负责生成 CouchDB 管理员密码。CouchDB 容器用 `sh -c` 等待共享卷中的密码文件出现，再交给官方入口脚本（`tini -- /docker-entrypoint.sh`）完成初始化。obsync 先开始监听，再在后台等待 CouchDB；等待期间同步面返回 `503`，控制台可以打开并显示原因（[02 §4.5](02-architecture.md)）。
- **三个命名卷**：`obsync-data`（控制存储与主密钥）、`obsync-secrets`（与 CouchDB 共享，CouchDB 只读挂载）、`couchdb-data`（笔记数据）。
- **端口**：同步面 `8080` 对外发布；管理面 `8081` 只发布到本机回环地址。
- **固定网段**：`backend` 网络固定为 `172.31.253.0/24`，网关 `172.31.253.1`，这样 `allowed_cidrs` 才能事先写好（§1.1）。

obsync 镜像基于 distroless（无 shell），以 uid 65532 运行；`/data` 与 `/secrets` 在镜像中预建为该用户所有、权限 `0700`，命名卷首次创建时继承。CouchDB 容器的入口脚本以 root 读取密码文件后再降权运行。

在镜像发布之前，在 `deploy/` 目录执行 `docker compose up -d --build` 在本机构建。

### 2.3 从源码部署（镜像发布之前）

**准备**：Docker（Engine 24 及以上，含 Compose v2）与 git；机器至少 2 GB 可用内存。

**第 1 步 · 获取代码**

```sh
git clone https://github.com/linstohu/obsync.git
cd obsync/deploy          # 之后的命令都在这个目录执行
```

**第 2 步 · 生成配置**

最简单的方式是回答几个问题，自动生成（§4.2；第一次会先构建镜像，约 5～15 分钟）：

```sh
./init.sh
```

也可以手工生成：复制示例配置，把 `sync.public_url` 改成**设备访问同步服务的地址**。设备与服务端不在同一台机器时，填服务端的局域网 IP 或域名，不能填 `localhost`。下面的 `sed -i.bak` 在 Linux 与 macOS 上通用：

```sh
cp config.example.toml config.toml
sed -i.bak 's#^public_url = "https://sync.example.com"#public_url = "http://192.168.1.10:8080"#' config.toml
sed -i.bak 's#^format = "json".*#format = "pretty"#' config.toml   # 可选：日志改为便于阅读的格式
rm config.toml.bak
grep -E '^(public_url|access|allowed_cidrs|format)' config.toml   # 检查结果
```

管理入口保持默认即可：`access = "private"`，只有本机（以及 SSH 隧道）能打开控制台，对应 §1.1 的方式 A。要从别的机器打开控制台，先完成部署，再按 §3.2 调整。

> 参考 compose 把网络固定为 `172.31.253.0/24`。这个网段与宿主机已有网络冲突时，`deploy/compose.yaml`（通过 override）和 `allowed_cidrs` 两处要一起修改。

**第 3 步 · 构建并启动**

首次构建需要编译 Rust，视机器性能约 5～15 分钟：

```sh
docker compose up -d --build
```

内存小于 4 GB 时，改为分两步，限制并行编译：

```sh
docker compose build --build-arg CARGO_BUILD_JOBS=1
docker compose up -d
```

**第 4 步 · 确认启动成功，记下管理员密码**

```sh
docker compose ps            # 两个容器都应是 running，couchdb 不应是 Restarting
docker compose logs obsync
```

日志中依次出现 `obsync started`（开始监听）、`CouchDB is ready` 与 `obsync ready` 即启动完成。`initial administrator created` 一段里有初始管理员密码，**只显示这一次**，先记下来。

没有出现 `obsync ready`？看 `CouchDB is not ready` 那几行给出的原因与 `hint`（§3.1），或执行 `./obsync doctor`；也可以对照 [10 §1](10-faq.md) 排查。

**第 5 步 · 登录控制台，添加设备**

在服务器本机用浏览器打开 `http://127.0.0.1:8081`；或者从自己的电脑建立 SSH 隧道后打开同一地址：

```sh
ssh -L 8081:127.0.0.1:8081 <服务器>
```

用 `admin` 和上一步的密码登录，按提示修改密码。之后按概览页的“开始使用”清单：创建仓库 → 添加设备。添加设备时，控制台会显示连接信息和二维码。

也可以用命令行完成同样的事（适合脚本）：

```sh
./obsync user create alice
./obsync vault create Notes --user alice
./obsync device create "Alice Mac" --vault Notes --user alice
```

最后一条命令输出 LiveSync 的连接信息（URI、Username、Password、Database name）。设备 token 只显示一次。

**第 6 步 · 在 LiveSync 中连接**

在 Self-hosted LiveSync 中选择远端类型 CouchDB，填入上一步的四项。桌面端可以使用 `http://`；移动端（iOS / Android）只能连接 HTTPS，需要你自己的反向代理（见 §1）。

- **第一台设备**：在 LiveSync 设置的维护（Maintenance）页执行“用本机覆盖服务器”（`Overwrite Server Data with This Device's Files`，旧版为 `Rebuild everything`），再在同步设置中选择 LiveSync 模式。新建的仓库没有数据，obsync 允许这次覆盖（见 [04 §4.6](04-sync-plane.md)）。
- **其他设备**：在第一台设备上用 `Copy settings as a new Setup URI` 生成 Setup URI，在新设备上导入；或者手动填写该设备自己的四项连接信息后，选择从服务器拉取（Fetch）。每台设备使用自己的 login 与 token。
- 设置向导中的“检查数据库配置”（Check database configuration）会显示失败：它读取 CouchDB 管理员配置，obsync 不对设备开放。服务端配置由 obsync 自动维护，忽略即可。

详细步骤与常见问题见 [10 §3–§5](10-faq.md)。

**清理**（删除容器与全部数据，**不可恢复**，只在想彻底重来时使用）：

```sh
docker compose down -v
```

### 2.4 平台支持与已知问题

| 平台 | 状态 |
|---|---|
| Linux x86_64，Docker Engine（Debian 13 实测） | 已验证：compose 部署、PouchDB 端到端复制 |
| macOS Intel，OrbStack | **不可用**：CouchDB 反复重启，见下文 |
| macOS（Apple Silicon 或 Docker Desktop）、Linux arm64、Windows | 未验证 |

**macOS 上 CouchDB 反复重启（退出码 134）**

**现象**：`couchdb` 容器处于 `Restarting (134)`；`docker compose logs couchdb` 中反复出现

```
OS monotonic time stepped backwards!
```

obsync 日志中随之反复出现 `CouchDB is not ready`。

**原因**：CouchDB 运行在 Erlang 虚拟机上。Erlang 每次读取操作系统的单调时钟都会检查它是否倒退，发现倒退立即中止进程；该检查在 Erlang 编译时固定启用（`erl_time.h` 中的 `ERTS_CHECK_MONOTONIC_TIME`），没有运行参数可以关闭。macOS 上的容器运行在一个 Linux 虚拟机中，当这个虚拟机的时钟源是不稳定的 `tsc` 时，单调时钟会出现亚毫秒级的倒退，CouchDB 随即崩溃。这是宿主环境的限制，修改 obsync 或 CouchDB 的配置都无法绕过。

**检查**容器所在虚拟机的时钟源：

```sh
docker run --rm alpine sh -c 'echo current: $(cat /sys/devices/system/clocksource/clocksource0/current_clocksource); echo available: $(cat /sys/devices/system/clocksource/clocksource0/available_clocksource)'
```

| 结果 | 结论 |
|---|---|
| `current` 是 `kvm-clock`、`hpet` 等非 `tsc` 时钟源 | 不受此问题影响 |
| `current` 是 `tsc`，但 `available` 中还有 `kvm-clock` 或 `hpet` | 可以临时切换（重启 Docker 运行环境后恢复），命令见下 |
| `available` 中只有 `tsc`（Intel Mac 上的 OrbStack 实测如此） | 这个环境无法稳定运行 CouchDB |

```sh
docker run --rm --privileged alpine sh -c 'echo kvm-clock > /sys/devices/system/clocksource/clocksource0/current_clocksource'
```

**在 macOS 上测试时的建议**：

- **推荐**：把服务端部署在 Linux 机器上（局域网中的机器或云服务器），Mac 上的 Obsidian 只作为客户端连接。这与真实部署一致。
- 尝试其他 Docker 运行环境（例如 Docker Desktop），先用上面的命令检查时钟源，不是只有 `tsc` 再部署。此组合未经验证。

### 2.5 发布的镜像

**一句话**：推送 `vX.Y.Z` 标签后，GitHub Actions 检查、构建、签名并发布镜像 `ghcr.io/linstohu/obsync`，同时生成一个草稿 Release，写好发布说明后手动发布。

**发布步骤**（维护者）：

1. 准备版本，放在同一个提交里：
   - 修改 `Cargo.toml` 中的 `version`；
   - 在 `CHANGELOG.md` 顶部为这个版本新增一节，标题为 `## [X.Y.Z] - YYYY-MM-DD`，按“新增 / 变更 / 修复 / 安全”列出对用户有影响的改动；
   - 重新生成 `web/openapi.json`（文档中的 `version` 来自 `Cargo.toml`）：`cargo run -p obsync -- openapi > web/openapi.json`。
2. `git tag vX.Y.Z && git push origin vX.Y.Z`。
3. 等待 `release` 工作流完成。草稿 Release 的“Changes”取自 `CHANGELOG.md` 中这个版本的一节；找不到这一节时工作流失败，不会发布任何东西。在 GitHub 上打开草稿 Release，补上经过测试的 CouchDB 与 LiveSync 版本（§6），然后发布。
4. 只在第一次发布时：在 GitHub 的 Packages 页面打开 `obsync`，确认可见性为 Public。新建的 package 可能默认为私有，此时其他人拉取镜像会被拒绝。

**工作流做的事**（`.github/workflows/release.yml`）：

| 步骤 | 内容 |
|---|---|
| 版本核对 | 标签必须等于 `Cargo.toml` 的版本，否则失败，不发布任何东西 |
| 检查 | 与 CI 相同：`cargo fmt`、`clippy`、全部测试（含真实 CouchDB）、控制台检查、PouchDB 与 Playwright 端到端测试 |
| 构建 | `linux/amd64` 与 `linux/arm64` 各在对应架构的机器上原生构建（不用 QEMU 模拟：模拟编译 Rust 慢数十倍），再合并为一个多架构镜像 |
| SBOM 与来源证明 | 由 BuildKit 生成 SPDX 格式的 SBOM 和构建来源证明（provenance），附在镜像中。二进制用 `cargo auditable` 构建，依赖清单嵌在二进制里，所以 SBOM 除基础镜像的 Debian 包外，还列出编译进 obsync 的全部 Rust crate。控制台的前端依赖打包在二进制内，不在 SBOM 中 |
| 签名 | 用 cosign 无密钥签名（GitHub OIDC 身份），签名对象是多架构镜像的摘要 |
| 标签 | `X.Y.Z`、`X.Y` 与 `latest`；预发布版本（如 `1.2.0-rc.1`）只打它自己的标签 |
| Release | 草稿 Release 附带 `compose.yaml`（由 `deploy/compose.yaml` 生成：去掉本地构建，镜像固定为本版本的摘要）、`config.example.toml`、`obsync`、`init.sh`、`backup.sh`、`restore.sh` 与 `SHA256SUMS` |

发布的 `compose.yaml` 用 `镜像:版本@摘要` 引用镜像：即使有人改动了标签，拉取到的仍是这次构建、签过名的镜像。升级就是换成新版本的 `compose.yaml`（§6.1）。

**验证签名**：

```sh
cosign verify ghcr.io/linstohu/obsync:X.Y.Z \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com \
  --certificate-identity-regexp '^https://github\.com/linstohu/obsync/\.github/workflows/release\.yml@refs/tags/v'
```

**查看 SBOM**：

```sh
docker buildx imagetools inspect ghcr.io/linstohu/obsync:X.Y.Z --format '{{ json (index .SBOM "linux/amd64").SPDX }}'
```

**CI**（`.github/workflows/ci.yml`）：推送到 `main` 与每个 Pull Request 都执行上表“检查”一行的全部内容；`release` 工作流复用它。只改动文档的提交不触发 CI：改动的文件全部是 Markdown（`*.md`）、`docs/` 下的文件或 `LICENSE` 时跳过；发布时仍然执行全部检查。Rust 的编译结果按 `Cargo.lock` 与工具链版本缓存，未变化的依赖不重复编译。

## 3. 配置参考

**大多数部署只需要改这几项**，其余保持默认：

| 配置项 | 什么时候改 | 详见 |
|---|---|---|
| `sync.public_url` | **必填**：设备访问同步服务的地址 | [10 §1.3](10-faq.md) |
| `sync.trusted_proxies` | 8080 前面有反向代理时，填代理地址 | [04 §2](04-sync-plane.md) |
| `admin.access` | **必填**：`private` 或 `public` | §1.1、§3.2 |
| `admin.allowed_cidrs` | `private` 时必填：允许打开控制台的地址 | §3.2 |
| `admin.trusted_proxies` | 8081 前面有反向代理时，填代理地址 | §3.2 |
| `admin.public_url` | 浏览器经域名访问控制台时，填地址栏里的地址 | §3.2 |
| `log.format` | 想直接阅读日志时改为 `pretty` | |

**优先级**：内置默认值 < `config.toml` < 环境变量 < 命令行参数。任何配置项都可以用环境变量 `OBSYNC__<SECTION>__<KEY>` 覆盖，例如 `OBSYNC__SYNC__PUBLIC_URL`；子表用双下划线继续连接。

**全部配置项与默认值**：

```toml
[sync]
listen            = "0.0.0.0:8080"
public_url        = "https://sync.example.com"   # 必填，写入设备连接信息
trusted_proxies   = []                            # CIDR 列表
cors_origins      = ["app://obsidian.md", "capacitor://localhost", "http://localhost"]
cors_extra_headers = []
max_request_body  = "64MiB"

[sync.limits]                                     # 单设备限流，见 04 §7
rate_per_second   = 20
burst             = 200
max_in_flight     = 16
max_longpoll      = 2

[sync.auth_budget]                                # 认证失败预算，见 04 §6
ip                = { failures = 20, window = "10m" }
login_ip          = { failures = 5,  window = "10m" }
leak_alert        = { distinct_ips = 3, window = "1h" }
lock_initial      = "1m"
lock_max          = "1h"

[sync.breaker]                                    # 熔断，见 04 §8
window            = "30s"
min_requests      = 20
failure_ratio     = 0.5
consecutive_connect_failures = 5
open_initial      = "15s"
open_max          = "2m"

[admin]
listen            = "0.0.0.0:8081"
access            = "private"                     # 必填："private" | "public"
allowed_cidrs     = ["127.0.0.1/32", "172.31.253.1/32"]  # private 时必填；第二项是参考 compose 网络的网关
public_url        = "https://admin.example.com"   # public 时必填，必须为 https
trusted_proxies   = []
metrics_cidrs     = []                            # 免登录访问 /readyz 与 /metrics 的网络
session_idle      = "30m"
session_max       = "12h"
reauth_window     = "5m"

[admin.login_budget]                              # 管理员登录失败预算，见 03 §5.3
ip                = { failures = 10, window = "10m" }
global_surge      = { failures = 30, window = "1m", max_delay = "5s" }

[couchdb]
url               = "http://couchdb:5984"
admin_user        = "admin"
admin_password_file = "/secrets/couchdb_admin_password"   # 不存在时自动生成

[storage]
path              = "/data/obsync.db"
master_key_file   = "/data/master_key"                    # 不存在时自动生成（仅新安装）
audit_retention   = "180d"                                # 审计事件保留期，最短 1 天；每天清理一次（07 §5）
backup_reminder   = "30d"                                 # 距上次备份超过这么久，控制台提醒备份（06 §3.1）；"0s" 关闭，否则最短 1 天

[log]
level             = "info"                        # 也接受按模块设置，如 "obsync::plane::admin=debug,info"
format            = "json"                        # 或 "pretty"
```

### 3.1 启动校验

**一句话**：配置有错时，obsync 在启动时就退出并说明原因，而不是带着错误配置运行。看到容器反复重启，先看 `docker compose logs obsync` 的最后几行。CouchDB 的问题不会让 obsync 退出：它照常监听，并在日志、控制台与 `/readyz` 中说明原因（见下文）。

以下情况**拒绝启动**：

| 类别 | 情况 |
|---|---|
| 配置格式 | 存在未知配置项，或值无法解析 |
| 必填项 | `sync.public_url` 缺失；`admin.access` 缺失 |
| 管理入口 | `private` 模式下 `allowed_cidrs` 为空，或包含 `0.0.0.0/0`、`::/0`；`public` 模式下 `public_url` 缺失或不是 `https://` |
| 监听 | 两个监听地址相同 |
| 审计保留期 | `storage.audit_retention` 短于 1 天 |
| 备份提醒 | `storage.backup_reminder` 不是 `0s` 且短于 1 天 |
| 主密钥 | 文件内容不是 32 字节的 Base64 编码，或与控制存储中的校验值不匹配；文件缺失，但控制存储已经记录过主密钥 |
| 机密文件 | 文件存在但为空 |
| 初始管理员 | 需要创建初始管理员，但部署者设定的用户名或密码不满足策略 |
| CouchDB | `couchdb.url` 不是 `http://`（CouchDB 只在内部网络访问） |

**CouchDB 未就绪时**：obsync 照常监听，在后台一直重试（[02 §4.5](02-architecture.md)），期间同步面返回 `503`。出现新原因时日志立即写一条 `CouchDB is not ready: <原因>`（warn，带 `reason` 代码与 `hint`），同一个原因每 60 秒最多写一次。启动后的前 30 秒同样的内容按 info 记录为 `CouchDB is not ready yet`：正常启动时 CouchDB 也需要几秒，出现一两条属于正常；控制台的系统页、`/readyz` 与 `doctor` 显示同样的原因。CouchDB 恢复后自动完成第一次调和，日志出现 `obsync ready`，不需要重启 obsync。

| 原因（`reason` 代码 / 日志中的说明） | 常见情况 | `hint` 建议 |
|---|---|---|
| `couchdb_name_resolution`：`the host name … cannot be resolved` | 容器之间的 DNS 出了问题，例如只重建了 obsync（§6.1）；或 `couchdb.url` 中的主机名写错 | 确认两个容器在同一网络；用 compose 时整体重建（`docker compose down && docker compose up -d`） |
| `couchdb_refused`：`nothing is listening at …` | CouchDB 没有运行，或仍在反复重启（§2.4） | 查看 `docker compose ps` 与 `docker compose logs couchdb` |
| `couchdb_timeout`：`… did not answer in time` | CouchDB 容器已停止（compose 中解析已停止容器的名称可能一直等待，而不是立即失败）、仍在启动或过载，或防火墙丢弃了连接 | 查看 `docker compose ps`、CouchDB 日志与主机防火墙 |
| `couchdb_admin_rejected`：`CouchDB rejected the obsync admin credentials` | 密码文件被替换，而 CouchDB 容器仍按旧密码创建（§7.3） | 整体重建，让 CouchDB 容器按当前密码文件重新创建 |
| `couchdb_unsupported_version`：`CouchDB … is not supported` | CouchDB 版本低于 3.3 | 换用 3.3 及以上版本（参考 compose 固定为 3.5） |
| `couchdb_unreachable`：其他（如 `connection reset`） | 网络异常 | 日志中附原始错误 |

以下情况**启动但告警**：

- `sync.public_url` 不是 `https://`。
- `public` 模式下 `admin.trusted_proxies` 为空。
- 仍然提供了初始管理员配置，但管理员已存在。
- 请求经过反向代理，但代理不在 `trusted_proxies` 中：某个面第一次收到来自私网地址、带 `X-Forwarded-For`、来源不在该面 `trusted_proxies` 中的请求时告警，原因与处理见 §3.2。
- CouchDB 被暴露：obsync 就绪后，在后台不带凭据访问一次 `sync.public_url` 的主机的 `5984` 端口（与 `doctor` 的 `exposure` 检查相同，超时 3 秒），得到 CouchDB 的响应时写一条 warn 日志与 `system.config_warning` 审计。只探测这一次、只从 obsync 所在的位置探测，没有告警不能证明 5984 没有暴露；需要时用 `doctor` 再查（§4.1）。

### 3.2 管理入口：`access`、`trusted_proxies`、`allowed_cidrs`、`public_url`

**一句话**：这四项决定谁能打开控制台、能不能登录。填错的典型表现是“浏览器显示无法连接”（来源不在 `allowed_cidrs`）或“登录页能打开但登录失败”（`public_url` 和地址栏不一致）。设计见 [05 §2](05-admin-plane.md) 与 [03 §5.5](03-security.md)。

**先理解：为什么需要 `trusted_proxies`**

obsync 需要知道每个请求**真正来自哪个地址**，用在三个地方：

- **`allowed_cidrs`**：`private` 时，只有来自这些网络的浏览器能打开控制台。
- **防暴力破解**：密码或 token 输错的次数按来源地址累计，超过上限就暂时锁定这个地址（[03 §5.3](03-security.md)、[04 §6](04-sync-plane.md)）。
- **日志、审计与告警**：例如管理员会话与设备最后一次连接的地址、“新地址登录管理员账号”告警。

浏览器直接连接 obsync 时，连接的来源就是浏览器的地址，不需要任何配置。但经过反向代理或隧道时，连接是代理发起的：

```
浏览器（地址 A）  →  反向代理（地址 P）  →  obsync
```

obsync 只能看到连接来自 P。代理会在请求头 `X-Forwarded-For` 中写上“原始客户端是 A”。问题是**这个请求头谁都能写**：一个能直接连到 obsync 的人，可以发送

```
X-Forwarded-For: 192.168.1.10
```

冒充 `allowed_cidrs` 里的地址，或者每次换一个地址，绕过按地址的失败次数限制。所以 obsync 只在连接来自 `trusted_proxies` 中的地址时才相信这个请求头；来自其他地址的连接，请求头一律忽略，客户端地址就是连接的来源。

**忘了填，或者填错了地址**时，不会有任何报错，同步与登录照常工作，但所有请求都被当作来自代理的地址 P：

| 用途 | 结果 |
|---|---|
| `allowed_cidrs` | P 在其中时，任何经过代理的人都能打开控制台；P 不在其中时，所有人都打不开 |
| 防暴力破解 | 所有人共用 P 一个地址：有人在外面乱试，会把你自己的设备一起锁住；按地址的限制也拦不住真正的攻击者 |
| 日志、审计与告警 | 记录的都是 P；“新地址登录”告警不再触发，出了问题查不到真实来源 |

为了发现这种情况，obsync 在同步面或管理面**第一次**收到“来自私网地址、带 `X-Forwarded-For`、但来源不在该面的 `trusted_proxies` 中”的请求时，写一条 warn 日志与 `system.config_warning` 审计（每个面在每次启动后最多一条）：

```
requests from 10.0.0.5 to the admin plane carry X-Forwarded-For, but 10.0.0.5 is not in admin.trusted_proxies, so client addresses are taken as 10.0.0.5; if it is your reverse proxy, add it to admin.trusted_proxies (docs/08 §3.2)
```

看到它时，确认消息中的地址是不是你的代理：是，就把它加入对应的 `trusted_proxies`；不是，说明有人在内网直接连接 obsync 并伪造请求头，obsync 已经忽略了它。来源是公网地址的请求不触发这条告警，因为公网上任何人都可以发送这个请求头。另外，`private` 时如果代理的地址既不在 `trusted_proxies` 也不在 `allowed_cidrs` 中，连接在读取请求之前就被关闭，obsync 看不到请求头，也就没有这条告警；这时的表现是浏览器无法连接，按下文的“先观察再填写”排查。同步面的 `sync.trusted_proxies` 按同样的规则工作，用于设备的连接。

**自查**：在控制台查看你自己的管理员会话（我的账号 → 会话）或设备详情中的“最近地址”。显示的是你的手机或电脑的地址，说明配置正确；显示的是代理的地址，说明 `trusted_proxies` 没有填对。

**obsync 如何判断一个请求**

每个到达 8081 的请求依次经过三步：

1. **确定客户端地址**。TCP 对端在 `admin.trusted_proxies` 中时，才读取 `X-Forwarded-For`：从右往左跳过可信代理，第一个不可信的地址就是客户端；对端不是可信代理时，对端地址就是客户端，它发送的 `X-Forwarded-For` 一律忽略。
2. **入口守卫**。`private` 时客户端地址必须在 `admin.allowed_cidrs` 中，否则直接关闭连接，不返回任何内容（浏览器只显示无法连接）；`public` 时不检查来源，但请求必须来自可信代理并带 `X-Forwarded-Proto: https`，否则返回 `421`。
3. **是否 HTTPS**。对端是可信代理且 `X-Forwarded-Proto` 为 `https` 时视为 HTTPS：发送 HSTS，会话 Cookie 使用 `__Host-` 前缀与 `Secure`。

之后，登录与所有修改操作还会检查浏览器发送的 `Origin`（防 CSRF）：必须等于“管理入口的源”，见下面的 `public_url`。

**如何确定各项的值**

按请求经过的路径，从外往里确定：

1. **`access`**：只有自己的设备或指定网络访问时用 `private`；管理入口要对任意网络开放、只靠管理员密码保护时用 `public`。经 VPN 或组网工具访问的部署仍属于 `private`。
2. **`trusted_proxies`**：列出**转发方**，即浏览器与 obsync 之间的反向代理、隧道或入口网关的地址。只列转发方，不要列客户端：列在这里的地址可以在 `X-Forwarded-For` 中声明任意客户端地址。浏览器直接连接 obsync 时留空。
3. **`allowed_cidrs`**（`private` 时必填）：列出**经第 1 步解析后**的客户端地址，即浏览器所在的设备或网络，而不是代理的地址。不接受 `0.0.0.0/0` 与 `::/0`，需要对任意地址开放时改用 `public`。
4. **`public_url`**：见下文。

不确定请求经过了哪些转发时，**先观察再填写**：临时打开入口守卫的调试日志，访问一次，再看被拒绝的连接来自哪里。

```sh
# config.toml 中临时设置 [log] level = "obsync::plane::admin=debug,info"，然后：
docker compose restart obsync
docker compose logs obsync | grep "refused by the entry guard"
```

日志中的 `peer=` 是 TCP 对端。如果它是代理的地址，把它加入 `trusted_proxies`，再看代理转发的 `X-Forwarded-For`（多数代理可以记录请求头），把其中最左边的客户端地址或其所在网段加入 `allowed_cidrs`。例如某个入口网关转发的请求头为

```
X-Forwarded-For: 2001:db8:42::7, 10.88.0.1, 10.88.0.2
X-Forwarded-Proto: https
```

右边两项是网关内部的两跳，最左边是浏览器所在的设备，相应的配置为 `trusted_proxies = ["10.88.0.0/24"]`、`allowed_cidrs = ["2001:db8:42::/48"]`。配置正确后恢复日志级别。

**经 Docker 发布端口时的来源地址**

- 从宿主机本机（含 SSH 隧道）连接发布的端口时，obsync 看到的来源是 compose 网络的网关 `172.31.253.1`，不是 `127.0.0.1`。所以参考配置的 `allowed_cidrs` 包含网关地址；其中的 `127.0.0.1/32` 只在不经 Docker、直接在宿主机上运行 obsync 时起作用。
- 把 8081 发布到所有网卡（例如为了让其他机器上的代理访问，见 §6.1）时要注意：容器网络未启用 IPv6，经宿主机 IPv6 地址到达的连接由 Docker 的用户态代理转入，来源同样显示为网关地址。此时 `allowed_cidrs` 或 `trusted_proxies` 中的 `172.31.253.1/32` 会放行这些连接。转发方的连接不经网关时（`peer=` 是代理自己的地址），从两个列表中删除网关地址；必须保留时，用宿主机防火墙阻止外部直接访问 8081。

**`public_url`：管理入口的源**

`Origin` 检查以“管理入口的源”为准：配置了 `admin.public_url` 时取它的源（协议、主机、端口），否则取浏览器实际使用的协议（第 3 步）加 `Host` 头。

- 填**浏览器地址栏中管理控制台的地址**，例如 `https://admin.example.com`。与浏览器实际地址不一致时（例如填了 `http://localhost:8081`，却经 `https://admin.example.com` 访问），登录页能打开，但登录与所有修改操作返回 `403 origin_mismatch`。
- `public` 时必填且必须是 `https://`。
- `private` 时可以不填，此时按请求推算；适合同一个入口有多个访问地址的情况，例如既经代理域名访问，又经 SSH 隧道以 `http://127.0.0.1:8081` 访问。经代理访问时，代理需要保留原始 `Host` 头，并在 HTTPS 时发送 `X-Forwarded-Proto: https`。

修改 `config.toml` 后执行 `docker compose restart obsync` 生效（§6.1）。

## 4. 命令行

**怎么执行**：obsync 运行在容器里，下表中的命令要在容器内执行。在 `deploy/` 目录用 `./obsync` 脚本即可，例如：

```sh
./obsync admin reset-password admin
./obsync device list
```

`deploy/obsync` 等同于 `docker compose exec obsync obsync`，另外做了两件事：自动带上 `compose.override.yaml`，在任何目录都能执行（例如从仓库根目录执行 `deploy/obsync device list`）；标准输入不是终端时（管道、脚本）不分配终端，所以 `--password-stdin` 可以直接接管道。obsync 必须正在运行；`restore` 是例外，见 §7.2。

下表的“命令”列是命令本身的名字，执行时把开头的 `obsync` 换成 `./obsync`：

| 命令 | 说明 |
|---|---|
| `obsync serve` | 运行服务（容器默认命令，一般不需要手动执行） |
| `obsync admin create <用户名>` | 创建管理员 |
| `obsync admin reset-password <用户名>` | 忘记密码时使用：重置密码并使其会话失效 |
| `obsync admin list` | 列出管理员 |
| `obsync user create <名称> [--display-name]` · `user list` | 创建 / 列出用户 |
| `obsync vault create <名称> [--user]` · `vault list` | 创建 / 列出仓库（只写期望状态，由调和器创建数据库） |
| `obsync vault reset <名称> [--user] --yes` | 删除仓库在服务器上的全部数据（调和器删除并重建数据库，设备凭据不变）。之后在保存完整笔记的设备上执行 LiveSync 的“覆盖服务器”，其他设备重新拉取 |
| `obsync device create <设备名> --vault <仓库> [--user] [--platform] [--read-only] [--login]` | 添加设备，显示一次连接信息 |
| `obsync device rotate-token <login>` · `device list` | 轮换 token（旧 token 立即失效）/ 列出设备 |
| `obsync migrate` | 只执行迁移（`serve` 启动时也会自动执行） |
| `obsync version` | 版本与构建信息 |
| `obsync init` | 交互式生成 `config.toml`，需要时生成 `compose.override.yaml`（§4.2）。用 `deploy/init.sh` 执行 |
| `obsync doctor` | 只读地检查配置、机密、控制存储、CouchDB 连接与配置、仓库状态、CouchDB 是否从外部可达、监听地址（§4.1） |
| `obsync backup <输出目录>` | 运行中生成控制存储的一致性快照与清单（§7.1）。完整备份用 `deploy/backup.sh` |
| `obsync restore <备份目录>` | 服务停止时放回控制存储（§7.2）。完整恢复用 `deploy/restore.sh` |

说明：

- 命令行与管理 API 调用同一套服务，写入同样的审计事件，操作者记为 `cli`。
- 密码**不接受命令行参数**（会出现在 `ps` 与 shell 历史中）：加 `--password-stdin` 从标准输入读取第一行，否则自动生成并显示一次，且首次登录必须修改。
- 只有一个用户时 `--user` 可以省略。
- 需要主密钥的命令（如创建仓库）只校验、不生成主密钥：安装必须先完整启动过一次 `serve`。
- `user`、`vault`、`device` 命令与控制台的功能重叠，保留用于脚本与排障。

### 4.1 `doctor`：一次检查全部

**一句话**：出了问题、或者改完配置想确认时，先执行 `doctor`。它只读不写，逐项给出结论；有问题的项下面附一行 `hint:` 说明下一步。

```sh
./obsync doctor                                        # obsync 正在运行时
docker compose run --rm --no-deps obsync doctor        # obsync 没在运行或反复重启时（./obsync 此时不可用）
```

第二种写法用同一个镜像、同一份配置与数据卷启动一个临时容器，只执行检查，不启动 CouchDB。

**输出示例**：

```
ok    config         /etc/obsync/config.toml
warn  config         sync.public_url is not HTTPS: device credentials will travel in clear text
ok    secrets        CouchDB admin password file /secrets/couchdb_admin_password
ok    secrets        master key /data/master_key (sha256:3e2d20685cf63097), matches the control store
ok    store          /data/obsync.db, schema version 2, 1 administrator(s), 2 vault(s), 3 device(s)
fail  couchdb        the host name `couchdb` cannot be resolved
                     hint: obsync and CouchDB must share a network. With docker compose, recreate the whole project: docker compose down && docker compose up -d (docs/08 §6.1)
skip  couchdb-config CouchDB is not reachable
ok    vaults         2 vault(s) ready
ok    exposure       CouchDB is not reachable at http://sync.example.com:5984/ from here
warn  listeners      nothing accepts connections at 127.0.0.1:8080 (sync plane)
                     hint: obsync is not running here; that is expected under docker compose run, otherwise see docker compose ps and docker compose logs obsync
warn  listeners      nothing accepts connections at 127.0.0.1:8081 (admin plane)
                     hint: ...

1 failed, 4 warning(s)
```

每行一个结论：`ok` 正常；`warn` 能运行但需要留意；`fail` 会导致启动失败或同步不可用；`skip` 前面的检查失败，这一项无法检查。存在 `fail` 时退出码为 `1`，否则为 `0`，可以用于脚本。

**检查项**：

| 名称 | 检查什么 | `fail` | `warn` |
|---|---|---|---|
| `config` | 读取并校验配置（与 §3.1 的启动校验相同） | 配置有错（之后的检查全部跳过） | §3.1 中“启动但告警”的各项 |
| `secrets` | CouchDB 管理员密码文件与主密钥文件 | 文件为空或不可读；主密钥格式错误或与控制存储不匹配；控制存储已记录主密钥而文件缺失 | 文件可被属主以外的用户读取；文件缺失（首次启动时会生成） |
| `store` | 控制存储：结构版本与对象数量 | 结构版本高于程序支持的版本（程序比数据旧） | 文件不存在（首次启动时创建）；结构版本较旧（下次启动时迁移）；还没有管理员 |
| `couchdb` | 用管理员凭据连接 CouchDB 一次，超时 5 秒 | 连不上（原因与提示同 §3.1）；拒绝管理员凭据；版本低于 3.3 | |
| `couchdb-config` | §5 中由调和器维护的节点配置 | | 与期望值不同（obsync 运行时调和器会改回；持续不同说明调和器没在工作） |
| `vaults` | 每个仓库的状态与调和器记录的最近错误 | | 仓库有调和错误；仓库停留在 `ready` 以外的状态 |
| `exposure` | 不带凭据访问 `sync.public_url` 的主机的 `5984` 端口，超时 3 秒 | 得到 CouchDB 的响应：CouchDB 被暴露了（违反 §1 的网络约定），立即移除端口映射 | |
| `listeners` | 连接 `sync.listen` 与 `admin.listen` | | 没有在监听：obsync 没有运行（用 `docker compose run` 执行时这是正常的） |

**它不做什么**：不生成任何机密、不迁移控制存储、不创建管理员、不修改 CouchDB、不写审计；输出中只有文件路径与主密钥指纹，不含任何机密。`exposure` 只能从 `doctor` 运行的位置探测，结论是“从这里连不上”，不能证明从互联网连不上；部署后仍应按 §1 从外部确认一次。

### 4.2 `init`：回答问题，生成配置

**一句话**：`init` 把 §1.1 的四种部署方式变成几个问题，生成 `config.toml` 中最容易填错的几项；需要把 8081 发布到网卡上时，一并生成 `compose.override.yaml`。它只生成配置，不生成任何机密（机密在首次启动时生成，§2.1）。

```sh
./init.sh             # 在 deploy/ 目录执行；会先构建镜像
./init.sh --force     # 已有 config.toml 时：先把它改名为 config.toml.bak.<时间>，再生成新的
```

`init.sh` 构建镜像后，以当前用户的身份在临时容器中运行 `obsync init --dir /out`（`deploy/` 挂载为 `/out`），并把本机的局域网地址作为默认值传给它（`--host-ip`）。直接用二进制时：`obsync init --dir deploy`。

**问题与生成的配置**：

| 问题 | 选项 | 生成 |
|---|---|---|
| 设备怎么访问同步服务（8080） | 局域网直连 | `sync.public_url = "http://<本机地址>:8080"`；提示移动端需要 HTTPS |
| | 经 HTTPS 代理或隧道 | `sync.public_url` 为输入的 `https://` 地址；`sync.trusted_proxies` 见下 |
| 管理员从哪里打开控制台（8081） | 只在本机或经 SSH 隧道（方式 A，推荐） | `private`，`allowed_cidrs = ["127.0.0.1/32", "172.31.253.1/32"]` |
| | 局域网或 VPN 内直连（方式 C） | `private`，`allowed_cidrs` 为输入的网段（默认本机地址所在的 `/24`）；生成 override |
| | 经 HTTPS 代理，只给自己的设备（方式 D） | `private`，`trusted_proxies` 为代理，`allowed_cidrs` 为输入的客户端网段，`public_url` 为输入的地址 |
| | 经 HTTPS 代理，任何网络都可打开（方式 B） | `public`，`trusted_proxies` 为代理，`public_url` 为输入的 `https://` 地址 |
| 代理在哪里（选了代理时） | 本机 | 代理地址为 compose 网关 `172.31.253.1/32`（代理应转发到 `127.0.0.1:8080` / `127.0.0.1:8081`） |
| | 另一台机器 | 代理地址为输入的地址或网段；管理面经它访问时生成 override |

其余配置项保持示例中的默认值与注释。生成前，`init` 用与启动相同的规则校验结果（§3.1），并显示摘要请你确认。

**不会覆盖已有文件**：`config.toml` 已存在时拒绝（`--force` 先备份再生成）；`compose.override.yaml` 已存在时不改动它，而是显示需要的内容请你自己合并。生成后执行 `docker compose up -d`：`init.sh` 已经构建（从源码）或拉取（发布版本）了镜像，不需要 `--build`。

## 5. CouchDB 要求

**一句话**：使用官方 CouchDB 3.5 镜像即可，需要的配置由 obsync 自动维护，不需要手动设置。

- 版本：3.3 及以上，推荐 3.5。
- 单节点模式。
- 调和器负责保持以下配置（被手动改掉后，最多 5 分钟内会被改回）：

| 配置 | 值 | 原因 |
|---|---|---|
| `chttpd/require_valid_user` | `true` | 拒绝匿名访问 |
| `chttpd_auth/require_valid_user` | `true` | 同上 |
| `chttpd/require_valid_user_except_for_up` | `true` | 只开放无状态的 `/_up`，供容器健康检查使用 |
| `chttpd/enable_cors` | `false` | CORS 由网关处理 |
| `chttpd/max_http_request_size` | `4294967296` | LiveSync 建议值 |
| `couchdb/max_document_size` | `50000000` | LiveSync 建议值 |
| 系统数据库 `_users`、`_replicator` | 存在 | 单节点初始化 |

## 6. 升级

**一句话**：升级时控制存储会自动迁移，迁移前自动生成快照；不支持降级。具体操作步骤见 §6.1。

- 版本号遵循语义化版本；同一主版本内保证配置与控制存储向前兼容。
- 控制存储只做前向迁移。`serve` 或 `migrate` 发现待执行的迁移时，先用 `VACUUM INTO` 在控制存储所在目录的 `backups/` 下生成快照（`obsync.db.pre-<版本>.<毫秒时间戳>`），再执行迁移；任何一步失败都拒绝启动。全新安装不生成快照。
- 控制存储的结构版本高于当前程序所支持的版本时（即降级），拒绝启动。
- 发布说明中列出经过测试的 CouchDB 与 LiveSync 版本。

### 6.1 更新参考 compose 部署

**先看你改了什么**，再选对应的操作：

| 改了什么 | 执行 |
|---|---|
| 只改了 `config.toml` | `docker compose restart obsync` |
| 拉取了新代码，或改了 compose 文件、override 文件、镜像 | 下面的完整步骤（`down` 再 `up`） |

**完整步骤**：整体重建整个 compose 项目，不要只重建 obsync。

```sh
git pull
docker compose down            # 不要加 -v
docker compose up -d --build
docker compose logs -f obsync  # 出现 obsync ready 后按 Ctrl+C
```

用发布的镜像安装时（§2.5），把第一行换成下载新版本的 `compose.yaml`，`up` 时不需要 `--build`（脚本有更新时一并下载）：

```sh
curl -fsSLO https://github.com/linstohu/obsync/releases/latest/download/compose.yaml
docker compose pull
docker compose down
docker compose up -d
```

**确认两个入口都在监听**（在部署机器上执行；返回任意 HTTP 状态码即可，`000` 表示没有在监听）：

```sh
curl -s -o /dev/null -w 'sync  %{http_code}\n' http://127.0.0.1:8080/
curl -s -o /dev/null -w 'admin %{http_code}\n' http://127.0.0.1:8081/
```

**为什么要 `down` 再 `up`**：项目已在运行时，`up -d --build` 只重建发生变化的服务，通常只有 obsync，`backend` 网络与 CouchDB 容器保持原样。实际部署中出现过这样的情况：运行了数小时的网络与 CouchDB 保持不动，只有 obsync 被重建，新容器无法经 Docker 内置 DNS 解析 `couchdb`，日志反复出现

```
WARN obsync::cli: CouchDB is not ready: the host name `couchdb` cannot be resolved reason="couchdb_name_resolution" hint="obsync and CouchDB must share a network. With docker compose, recreate the whole project: docker compose down && docker compose up -d (docs/08 §6.1)"
```

（之前的版本在这种情况下等待 120 秒后退出、由 Docker 重启，同步与管理入口同时不可用，看起来像网络不通，日志为 `CouchDB did not become ready`。现在 obsync 保持运行，控制台可以打开并显示原因，同步面返回 `503`，见 [02 §4.5](02-architecture.md)。）两个容器此时都在同一个网络中，`down` 后再 `up` 即恢复；确切原因没有查明。整体重建的停机时间与只重建 obsync 相当，所以统一采用这种方式。若整体重建后仍出现上述错误，问题在宿主机的 Docker 网络（例如防火墙规则影响了容器 DNS），可以借用 busybox 在 obsync 的网络命名空间中排查（obsync 镜像没有 shell）：

```sh
docker run --rm --network container:obsync-obsync-1 busybox nslookup couchdb 127.0.0.11
```

**`down` 保留哪些东西**：`down` 删除容器与 `backend` 网络，不删除命名卷。

| 数据 | 所在卷 | `down` 之后 |
|---|---|---|
| 用户、仓库、设备、管理员、主密钥 | `obsync-data` | 保留 |
| CouchDB 管理员密码 | `obsync-secrets` | 保留 |
| 笔记数据 | `couchdb-data` | 保留 |

设备不需要重新配置。**会删除数据的操作**：`down -v`、`docker volume prune`、`docker system prune --volumes`、`docker volume rm`。

**`restart` 的作用范围**：配置文件以只读方式挂载，`restart obsync` 会重新读取 `config.toml`。但 `restart` 不读取 compose 文件，端口、环境变量、镜像的改动必须用完整步骤。

**本地修改 compose**：不要直接编辑 `deploy/compose.yaml`（之后 `git pull` 会冲突），在同一目录新建 `compose.override.yaml`，只写与参考文件不同的部分。例如让其他机器上的可信代理访问管理面：

```yaml
# deploy/compose.override.yaml
services:
  obsync:
    ports: !override
      - "8080:8080"
      - "8081:8081"   # 不再限于本机回环地址；入口仍由 admin.access 与 allowed_cidrs 控制
```

- `!override` 表示替换而不是合并列表。省略它会同时发布 `127.0.0.1:8081` 与 `8081`，启动时端口冲突。需要 Docker Compose 2.24.4 及以上。
- 在 `deploy/` 目录中执行不带 `-f` 的 `docker compose` 时，override 文件会自动合并，本文的命令都是这样写的；一旦用 `-f` 指定文件，就必须把它也列出：`docker compose -f deploy/compose.yaml -f deploy/compose.override.yaml ...`。用 `docker compose config` 查看合并结果。`deploy/` 下的脚本（`obsync`、`backup.sh`、`restore.sh`）会自动带上 override 文件，在任何目录执行都可以。
- 不要把整个 `compose.yaml` 复制成 override 文件：复制件中的旧内容会在以后覆盖参考文件的更新。
- 与 `deploy/config.toml` 一样，`deploy/compose.override.yaml` 属于单个部署，已在 `.gitignore` 中排除。
- 8081 发布到所有网卡后，注意 §3.2 中关于网关地址的说明。

## 7. 备份与恢复

**一句话**：三样东西要一起备份，缺一样都会有损失。用 `deploy/backup.sh` 一条命令在**不停机**的情况下备份全部三样；恢复时先停止服务，再用 `deploy/restore.sh` 放回。

| 内容 | 在哪里 | 缺了会怎样 |
|---|---|---|
| 控制存储 | 数据卷 `obsync-data` 中的 `obsync.db` | 用户、仓库、设备全部丢失，所有设备都无法认证 |
| 主密钥 | 数据卷 `obsync-data` 中的 `master_key` | 已初始化的控制存储拒绝启动（§3.1），控制存储备份无法使用 |
| 笔记数据 | 数据卷 `couchdb-data` | 笔记需要从设备重新上传 |

CouchDB 管理员密码（`obsync-secrets`）不需要备份：CouchDB 管理员不保存在 `couchdb-data` 中，官方镜像在创建容器时按密码文件写入容器内的 `etc/local.d/docker.ini`。密码文件丢失时 obsync 会生成新的，见 §7.3。

### 7.1 备份

```sh
./backup.sh ~/obsync-backups                          # 控制存储 + 笔记数据
./backup.sh ~/obsync-backups --master-key-to <路径>   # 同时把主密钥导出到另一个位置
```

生成目录 `~/obsync-backups/obsync-backup-<UTC 时间>/`：

| 文件 | 内容 | 怎么得到 |
|---|---|---|
| `control/obsync.db` | 控制存储的一致性快照 | `obsync backup`（`VACUUM INTO`，运行中执行） |
| `control/manifest.json` | 备份清单，见下文 | `obsync backup` |
| `couchdb/indexes.tar` | CouchDB 视图索引（`data/.shards`） | 运行中复制数据卷 |
| `couchdb/data.tar` | CouchDB 数据文件（`data/shards` 与系统数据库） | 运行中复制数据卷，在索引之后 |
| `SHA256SUMS` | 以上文件的校验和 | 脚本生成 |

- **不停机**：控制存储用 SQLite 的 `VACUUM INTO` 生成事务一致的快照；CouchDB 的文件是只追加格式，官方说明可以在运行中随时复制，并要求先复制索引、再复制数据文件（索引比数据新会触发索引全量重建）。
- **主密钥默认不放进备份目录**：拿到备份目录和主密钥的人能解密存储账号密码。用 `--master-key-to` 导出到另一个位置（例如另一块盘或密码管理器的附件），文件权限 `0600`。主密钥不会变化，导出一次、妥善保管即可；`manifest.json` 中的 `master_key_fingerprint` 用于确认手头的主密钥属于这份备份。
- 备份目录权限 `0700`。
- 备份文件不会自动清理，按需删除旧备份。
- **控制台的备份提醒**：`obsync backup`（`backup.sh` 的第一步）成功时，在控制存储中记下这次备份的时间，并写一条审计 `system.backup_completed`。时间在生成快照之前写入、快照失败时撤回，所以从这份备份恢复后，记下的仍是这份备份的时间。距离上次备份超过 `storage.backup_reminder`（默认 30 天）时，控制台概览提醒管理员（[06 §3.1](06-admin-console.md)）。

**`obsync backup <输出目录>`**：脚本的第一步，也可以单独使用。它只备份控制存储，在 `<输出目录>` 下生成 `obsync-backup-<UTC 时间>/`，含 `obsync.db` 与 `manifest.json`，最后一行输出该目录的路径。它不执行迁移，控制存储的结构版本高于程序支持的版本时拒绝。在容器中执行时，输出目录要在数据卷内（如 `/data/backups`），再用 `docker compose cp` 取出，`backup.sh` 就是这样做的。

`manifest.json` 示例：

```json
{
  "format": 1,
  "kind": "control_store",
  "created_at": "2026-12-17T03:00:00Z",
  "obsync_version": "0.5.0",
  "schema_version": 2,
  "installation_id": "0193c7…",
  "master_key_fingerprint": "sha256:3f9a1c0d5e7b2a46",
  "files": { "obsync.db": "sha256:…" },
  "counts": { "admins": 1, "users": 1, "vaults": 2, "devices": 3 },
  "vaults": [ { "name": "Notes", "couch_db": "v_0193c7…" } ]
}
```

- `master_key_fingerprint` 是主密钥 SHA-256 的前 8 字节，不能由它推算出主密钥。
- `counts` 与 `vaults` 用于恢复后核对；清单中不含任何机密。

### 7.2 恢复

恢复会**覆盖**当前的控制存储与笔记数据。在备份之后新增的设备、仓库和修改都会丢失；被覆盖的控制存储会先移到 `backups/obsync.db.before-restore.<毫秒时间戳>`。

```sh
./restore.sh ~/obsync-backups/obsync-backup-<时间>    # 1. 停止服务，放回控制存储与笔记数据
docker compose up -d                                  # 2. 启动，调和器自动修复两者之间的差异
```

`restore.sh` 依次：

1. 用 `SHA256SUMS` 校验备份文件，任何一个不匹配就停止，不做任何修改。
2. 停止两个服务（容器还不存在时先创建）。
3. 在临时容器中执行 `obsync restore`（见下文）放回控制存储。
4. 清空 `couchdb-data` 数据卷，先解开 `data.tar` 再解开 `indexes.tar`，保留文件属主。

可选参数：`--master-key <文件>` 在主密钥缺失时放回导出的主密钥；`--couchdb-only` 只恢复笔记数据（§7.3）。

**`obsync restore <备份目录> [--master-key <文件>] [--force]`**：`restore.sh` 用 `docker compose run --rm --no-deps --user 0:0` 在一个临时容器中执行它（以 root 运行才能读取属主为部署者的备份目录；放回的文件会交还给数据目录的属主）。此时 `serve` 不能在运行：控制存储的 `-wal` 或 `-shm` 文件存在时视为仍在使用而拒绝，确认服务已停止、文件是崩溃遗留时才用 `--force`。它：

1. 校验 `manifest.json` 与 `obsync.db` 的校验和。
2. 备份的结构版本高于程序支持的版本时拒绝；低于时照常恢复，下次启动时自动迁移。
3. 用 `storage.master_key_file` 中的主密钥验证备份（§2.1 的校验值）。文件不存在时，安装 `--master-key` 给出的主密钥（指纹必须与清单一致）；文件已存在时绝不覆盖，`--master-key` 与它不一致就拒绝；仍然没有，或者不匹配，就拒绝并提示需要的 `master_key_fingerprint`。绝不生成新主密钥。
4. 把现有的 `obsync.db`（连同 `-wal`、`-shm`）移到 `backups/obsync.db.before-restore.<毫秒时间戳>`，再把备份复制到 `storage.path`，权限 `0600`。
5. 写审计 `system.restored`（`detail` 含备份的 `created_at` 与 `installation_id`）。

在全新的机器上恢复：按 §2.3 的第 1–2 步准备代码与配置，构建镜像（`docker compose build`），然后：

```sh
./restore.sh <备份目录> --master-key <导出的主密钥>
docker compose up -d
```

CouchDB 管理员密码会重新生成，不影响恢复（见 §7 开头）。

### 7.3 只丢了某一样时

| 丢失 | 处理 |
|---|---|
| 主密钥（控制存储还在） | 放回导出的主密钥。没有导出过就无法恢复这份控制存储：只能清空 `obsync-data` 重新部署，重新创建用户、仓库与设备，笔记从设备重新上传 |
| CouchDB 管理员密码文件 | obsync 启动时生成新密码。CouchDB 容器只在创建时写入管理员，所以必须整体重建（`down` 再 `up -d`，§6.1）才会改用新密码；只 `restart` 时 CouchDB 仍认旧密码，obsync 拒绝启动（§3.1） |
| 笔记数据（控制存储还在） | 只恢复 `couchdb/`：`./restore.sh <备份目录> --couchdb-only`；或者清空 `couchdb-data`，由调和器重建空数据库，再在保存完整笔记的设备上执行“覆盖服务器” |

## 8. 可观测性

**日志**：默认 JSON（`log.format = "pretty"` 改为便于阅读的格式）。每个请求在响应体发送完毕（或连接中断）时写一条 `request completed`，字段如下。排查时常用的命令见 [10 §7](10-faq.md)。

| 字段 | 说明 |
|---|---|
| `request_id` | 每个请求新生成，同时作为响应头 `X-Request-Id` 返回；客户端提供的值被忽略 |
| `plane` | `sync` 或 `admin` |
| `method` | HTTP 方法 |
| `route` | 同步面：路由类别（如 `changes`、`bulk_docs`，被拒绝时为拒绝类别，见 [10 §7.3](10-faq.md)）。管理面：路由模板（如 `/api/vaults/{id}`），控制台页面为 `console`。认证前被拒绝的请求没有这一项。不记录实际路径：同步面的路径含文档 ID |
| `client_ip` | 客户端地址；经可信代理时取转发头中的地址（§3.2） |
| `device_id`、`vault_id` | 同步面，设备认证成功后 |
| `admin_id` | 管理面，登录成功或会话有效时 |
| `status` | 响应状态码 |
| `latency_ms` | 从收到请求到发出响应头的时间（与指标相同） |
| `duration_ms` | 到响应体发送完毕的时间；长轮询的挂起时间计在这里 |
| `bytes_up`、`bytes_down` | 请求体与响应体的字节数，不含 HTTP 头 |
| `aborted` | 仅在响应体未发送完毕连接就中断时出现，值为 `true` |

**指标**：`/metrics`，Prometheus 文本格式，在管理面（`8081`）上。需要登录，或者来源地址在 `admin.metrics_cidrs` 中（与 `/readyz` 相同）；`private` 模式下来源还必须先通过 `allowed_cidrs`（§3.2）。

| 指标 | 类型 | 说明 |
|---|---|---|
| `obsync_build_info{version}` | gauge | 恒为 1，标签是 obsync 版本 |
| `obsync_sync_requests_total{route,status}` | counter | 同步请求数。`route` 是路由类别（与日志中的 `route` 相同，如 `changes`、`bulk_docs`），认证失败等未到路由判断的请求为 `none`；`status` 是响应状态码 |
| `obsync_sync_request_duration_seconds{route}` | histogram | 从收到请求到发出响应头的时间；不含响应体的传输，所以长轮询的挂起时间只在 CouchDB 推迟响应头时计入 |
| `obsync_sync_bytes_total{direction}` | counter | 同步面的请求体（`direction="up"`）与响应体（`"down"`）字节数，不含 HTTP 头 |
| `obsync_sync_active_longpolls` | gauge | 当前挂起的 `_changes` 长轮询与持续连接 |
| `obsync_auth_failures_total{plane}` | counter | 认证失败，包括锁定期间被直接拒绝的尝试；`plane` 为 `sync` 或 `admin` |
| `obsync_lockouts_active{plane}` | gauge | 当前生效的锁定 |
| `obsync_breaker_state` | gauge | 同步面熔断：`0` 关闭（正常）、`1` 半开（试探）、`2` 打开（暂停转发） |
| `obsync_reconcile_runs_total{result}` | counter | 调和器对单个仓库的调和次数，`result` 为 `ok` 或 `error` |
| `obsync_devices_online` | gauge | 最近 3 分钟有请求的设备数 |
| `obsync_couchdb_up` | gauge | 抓取时用管理员凭据访问 CouchDB 一次（超时 2 秒），成功为 `1` |

计数器在 obsync 重启后从 0 开始，用 `rate()` / `increase()` 计算即可。

**接入 Prometheus**：把 Prometheus 所在的地址加入 `metrics_cidrs`（`private` 模式下同时加入 `allowed_cidrs`），然后：

```yaml
scrape_configs:
  - job_name: obsync
    static_configs:
      - targets: ["obsync-host:8081"]
```

常用告警条件：`obsync_couchdb_up == 0`、`obsync_breaker_state == 2`、`increase(obsync_auth_failures_total[15m])` 突增、`increase(obsync_reconcile_runs_total{result="error"}[1h]) > 0`。

**健康检查**：`/healthz`（存活，无需登录）、`/readyz`（就绪：控制存储与 CouchDB 可用、首次调和已完成）。
