<div align="center">

<img src="web/public/favicon.svg" width="84" height="84" alt="">

# Obsync

**Obsidian 自托管同步。** 为 [Self-hosted LiveSync](https://github.com/vrtmrz/obsidian-livesync)
插件提供你自己的同步服务端：每台设备一份凭据，CouchDB 不暴露在网络上，一切在 Web 控制台里管理。

[![CI](https://github.com/linstohu/obsync/actions/workflows/ci.yml/badge.svg)](https://github.com/linstohu/obsync/actions/workflows/ci.yml)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)
![Platforms](https://img.shields.io/badge/platform-linux%2Famd64%20%7C%20linux%2Farm64-lightgrey)

[English](README.md) · 简体中文

</div>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/console-dark.png">
  <img alt="Obsync 控制台的设备列表：两台设备在线，一台因令牌错误被锁定" src="docs/assets/console-light.png">
</picture>

## 为什么需要它

Self-hosted LiveSync + CouchDB 是成熟的 Obsidian 自托管同步方案，但直接把 CouchDB 放到网络上，会遇到四个问题：

- **攻击面大**：CouchDB 是通用数据库，暴露它就同时暴露了管理接口、`_users` 和 `_config`。
- **没有“设备”的概念**：所有手机和电脑共用一个数据库密码，丢一部手机就得在所有设备上改密码。
- **管理工具不对口**：Fauxton 面向数据库管理员，而你想做的是“给 Alice 的 iPad 开通她的 Notes 仓库”。
- **缺少防护**：暴力破解和失控的客户端可以直接打到你的数据上。

Obsync 是放在 CouchDB 前面的网关，解决上面四个问题。LiveSync 插件无需任何修改，只是把连接的对象从 CouchDB 换成 Obsync。

## 功能

- **每台设备独立的 login 和 token**：单独发放、轮换、停用或吊销一台设备，不影响其他设备。token 由服务端生成，只保存 SHA-256 摘要。
- **一台设备，一个仓库**：每台设备只能访问一个仓库（读写或只读），并且只放行 LiveSync 需要的请求，其余默认拒绝。
- **CouchDB 永不暴露**：CouchDB 不发布任何端口，设备和管理员只能访问 Obsync。同步流量用每个仓库自己的存储账号转发，绝不使用 CouchDB 管理员凭据。
- **内置防护**：令牌或密码多次错误后锁定；同一令牌从多个地址失败时告警（疑似泄露）；CouchDB 异常时自动熔断；每一次变更都写入审计日志。
- **不用看说明书的控制台**：管理用户、仓库、设备；分步骤添加设备，LiveSync 扫码即可接入；实时状态；命令面板；浅色与深色主题；中英文；符合 WCAG 2.2 AA。
- **运维工具齐全**：`init` 通过问答生成配置，`doctor` 端到端检查部署，`backup.sh` / `restore.sh` 备份与恢复数据、密钥和 CouchDB。提供 Prometheus 指标与结构化日志。
- **两个容器，无需事先准备机密**：Obsync 加官方 CouchDB 镜像。CouchDB 密码、主密钥和初始管理员密码都在首次启动时自动生成。

## 工作原理

```mermaid
flowchart LR
    D["设备<br/>（LiveSync）"] -- "login + token" --> S[":8080 同步"]
    A["管理员<br/>（浏览器）"] -- "用户名 + 密码" --> M[":8081 控制台"]
    subgraph Obsync["Obsync（单一二进制）"]
        S
        M
        R["调和器"]
        C[("控制存储<br/>SQLite")]
    end
    S -- "仓库的存储账号" --> DB[("CouchDB<br/>仅内部网络")]
    R -- "创建数据库、<br/>账号与权限" --> DB
```

同步面与管理面是两个独立的监听，路由和凭据都互不相通：设备 token 无法登录控制台，管理员密码也无法用于同步。管理员只修改期望状态，由调和器让 CouchDB 与之保持一致。TLS、域名和反向代理沿用你现有的设施。

## 快速开始

需要 Docker（Engine 24 及以上，含 Compose v2）、git，以及约 2 GB 可用内存。

```sh
git clone https://github.com/linstohu/obsync.git
cd obsync/deploy
./init.sh                      # 回答几个问题，生成 config.toml
docker compose up -d --build   # 首次构建需要编译 Rust，约 5～15 分钟
docker compose logs obsync     # 初始管理员密码只显示这一次
```

日志出现 `obsync ready` 后，在服务器上（或经 SSH 隧道）打开 `http://127.0.0.1:8081`，登录、创建仓库、添加设备。控制台会给出一个二维码供 LiveSync 扫描，也列出可以复制的连接信息。

每次发布都会在 GitHub Container Registry 提供签名的多架构镜像，届时安装不再需要源码，也不需要编译。两种方式、代理后面的网络布局、升级和备份，见[部署与运维](docs/08-deployment-operations.md)。

## 项目状态

Obsync 1.0 是第一个稳定版本。它由单元测试、集成测试和针对真实 CouchDB 的浏览器测试覆盖，每次推送都在 CI 中运行，并已在真实设备上配合 Self-hosted LiveSync 日常使用。1.x 之内，配置、数据和管理 API 保持兼容；每个版本的改动见[更新日志](CHANGELOG.md)，后续计划见[路线图](docs/09-roadmap.md)。

## 文档

设计文档是代码实现的依据，目前使用中文。

| 文档 | 内容 |
|---|---|
| [产品概述](docs/01-overview.md) | 要解决的问题、目标、非目标与核心概念 |
| [架构](docs/02-architecture.md) | 组成部分、请求流程、启动过程 |
| [安全设计](docs/03-security.md) | 威胁模型、认证、机密管理、剩余风险 |
| [部署与运维](docs/08-deployment-operations.md) | 安装、配置、升级、备份、可观测性 |
| [常见问题](docs/10-faq.md) | 按现象排查 |
| [全部文档](docs/README.md) | 同步面、管理面、控制台、数据模型、路线图 |

## 参与开发

```sh
cargo test                     # Rust 测试（未设置 OBSYNC_TEST_COUCHDB_URL 时跳过真实 CouchDB 测试）
cd web && pnpm install && pnpm check
```

[AGENTS.md](AGENTS.md) 列出了常用命令、约定，以及每一次改动都必须遵守的安全约束。

## 许可与致谢

Obsync 以 [Apache License 2.0](LICENSE) 授权。

感谢 vorotamoroz 的 [Self-hosted LiveSync](https://github.com/vrtmrz/obsidian-livesync) 与 [Apache CouchDB](https://couchdb.apache.org/)。

Obsync 是独立项目，与 Obsidian 没有任何关联，也未获其认可；它不是 Obsidian 官方的同步服务 [Obsidian Sync](https://obsidian.md/sync)。“Obsidian”是 Dynalist Inc. 的商标。
