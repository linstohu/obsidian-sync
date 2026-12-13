# obsync

> 工作名称，正式名称待定。

自托管的 Obsidian 同步服务端。设备使用 [Self-hosted LiveSync](https://github.com/vrtmrz/obsidian-livesync) 插件同步；obsync 把 CouchDB 封装在内部，对外只提供两个入口：

- **同步入口**：按设备认证（HTTP Basic：login + token），每台设备只能同步被授权的一个仓库。
- **管理入口**：Web 控制台，管理员在这里管理用户、仓库和设备。是否对外公开由部署者决定。

> 状态：**设计阶段**。设计文档见 [`docs/`](docs/README.md)。

## 架构一览

```
设备（LiveSync）──▶ 同步面 :8080 ─┐
                                  ├─ obsync（单一二进制，内嵌控制台）─▶ CouchDB（不对外暴露）
管理员浏览器 ─────▶ 管理面 :8081 ─┘          └─ 控制存储（SQLite）
```

部署只需要两个容器：`obsync` 与官方 `couchdb`。TLS 与域名由部署者现有的设施提供。

## 仓库结构

```
crates/obsync/   网关（Rust）：同步面、管理面、调和器、命令行
web/             控制台前端，构建后内嵌进 obsync
deploy/          参考部署（compose.yaml、示例配置）
docs/            设计文档
```
