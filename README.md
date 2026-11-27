# IP 配置切换器

Windows 平台上保存并一键切换多套 IPv4 网络配置的小工具。

保存好「办公室内网」「机房管理网」「家庭宽带」等多套 IP / 掩码 / 网关 / DNS 方案，
换网络时点一下就能切过去，不用再翻控制面板逐项改。

---

## 一、快速开始

1. 找到 `IPSwitcher-x64.exe`（64 位系统）或 `IPSwitcher-x86.exe`（32 位系统）
2. **右键 → 以管理员身份运行**
   （程序已声明需要管理员权限，正常双击也会弹 UAC 确认框）
3. 右上角「网卡」下拉框选择要配置的网卡，如「以太网」「WLAN」
4. 点左下角 **「+ 新建方案」**
5. 填写方案名称、IP 地址、子网掩码、默认网关、DNS
   - 也可以先点「从当前网卡读取」，把现有配置抓下来当基础，不用手抄
6. 点 **「保存」**

以后切换网络时：左侧点选方案 → 确认右上角网卡 → 点 **「一键应用」**，完成。

---

## 二、界面说明

| 区域 | 说明 |
|---|---|
| 顶栏「网卡」 | 选择要配置的目标网卡，点「刷新」重新扫描 |
| 蓝色状态条 | 实时显示所选网卡当前的 IP / 掩码 / 网关 / DNS |
| 左侧「配置方案」 | 已保存的方案列表，圆形标记 **S** = 静态 IP，**A** = 自动获取(DHCP) |
| 右侧表单 | 编辑当前方案的各项参数 |
| 底部「一键应用」 | 把当前方案写入所选网卡，并自动回读校验 |

---

## 三、功能要点

### 多套方案，自由命名

方案数量不限，名称随便起（办公室、机房、客户现场……）。

### 静态 IP 与 DHCP 都支持

- **静态**：填 IP、掩码、网关、DNS
- **DHCP**：勾选「自动获取 IP 地址（DHCP）」，应用后该网卡切回自动获取

### 从现有网卡读取

点「从当前网卡读取」把网卡当前配置直接抓进表单，改名保存即可，
不用手抄参数，也不怕抄错。

### 保存时自动校验

- IP / 掩码 / 网关 / DNS 格式检查
- **网关必须与 IP 处于同一网段**，否则拒绝保存（这条能挡掉绝大多数「配完连不上」的手误）

### 应用后自动回读核对

执行完 `netsh` 命令后会重新读取网卡真实配置进行比对，
避免出现「界面显示成功、实际没生效」的情况。

### 绿色免安装

单个 exe，复制到 U 盘就能用。

---

## 四、系统兼容性

| 项目 | 说明 |
|---|---|
| Windows 7 SP1 | ✅ 支持（32 位 / 64 位） |
| Windows 8 / 8.1 | ✅ 支持 |
| Windows 10 | ✅ 支持 |
| Windows 11 | ✅ 支持 |
| 运行库依赖 | ❌ 无，纯原生程序，不用装 .NET / VC++ |
| 管理员权限 | ⚠️ 必需（修改网卡配置的前提） |

> **关于 Win7 支持**
> Rust 官方从 1.78 起把 `*-pc-windows-*` 目标的最低系统要求提到了 Windows 10，
> 新版标准库会静态导入 `WaitOnAddress`、`ProcessPrng` 等 Win8+/Win10+ 才有的 API。
> 本项目在 `res/win7_compat.c` 里为这些 API 提供了功能等价的 Win7 实现，
> 并通过链接器包装脚本（`linker-wrapper*.sh`）让本地实现优先于系统导入库，
> 使 exe 的导入表中不再出现这些 DLL。已通过 `objdump` 逐项核查。

---

## 五、配置文件

配置文件为 `profiles.json`，保存位置：

1. **优先**：exe 所在目录（便携模式，移动 exe 时配置一起走）
2. **回退**：exe 目录无写入权限时（例如放在 `C:\Program Files`），存到 `%APPDATA%\IPSwitcher\`

格式为明文的 JSON，可直接备份、也可复制给同事。

```json
{
  "profiles": [
    {
      "id": "p1",
      "name": "办公室内网",
      "adapter": "以太网",
      "dhcp": false,
      "ip": "192.168.1.100",
      "mask": "255.255.255.0",
      "gateway": "192.168.1.1",
      "dns1": "223.5.5.5",
      "dns2": "114.114.114.114"
    }
  ],
  "last_selected": "p1",
  "last_adapter": "以太网"
}
```

---

## 六、常见问题

**Q：提示「权限不足」或应用失败？**
请右键 → 以管理员身份运行。修改网卡配置必须管理员权限。

**Q：网卡列表里找不到我的网卡？**
点右上角「刷新」。程序默认隐藏了回环、VMware、VirtualBox、Hyper-V、TAP 等虚拟网卡；
若确实需要配置虚拟网卡，可修改 `src/net.rs` 中的 `virtual_kw` 过滤关键字后重新编译。

**Q：应用后网络不通？**
先检查网关与 IP 是否同网段（保存时会拦下这种情况）。
若网卡近期改过名，刷新列表后重新选择即可。

**Q：切换后需要重启吗？**
不需要，配置立即生效。

**Q：杀毒软件报毒？**
这是未做代码签名的 Rust 程序常见的误报。可加白名单，或按下方步骤自行从源码编译。

---

## 七、从源码编译

### Linux 交叉编译（推荐）

依赖：

```bash
# Rust
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh

# 目标平台
rustup target add x86_64-pc-windows-gnu
rustup target add i686-pc-windows-gnu

# MinGW 链接器
apt install gcc-mingw-w64-x86-64 gcc-mingw-w64-i686
```

编译：

```bash
./build.sh
```

产物在 `dist/` 目录。

### Windows 本机编译

需要安装 Rust（MSVC 工具链）与 Visual Studio Build Tools：

```powershell
cargo build --release
```

产物：`target\release\IPSwitcher.exe`

> 注意：本机编译走 MSVC 工具链时不会使用 `linker-wrapper*.sh`，
> Win7 兼容层不生效，产物仅适用于 Windows 10/11。
> 如需 Win7 支持，请用 Linux 交叉编译或自行配置等价的链接器参数。

---

## 八、技术实现

| 层次 | 选型 | 说明 |
|---|---|---|
| 语言 | Rust 2021 | 单文件输出，无运行时依赖 |
| 界面 | Slint 1.19（Fluent 主题） | 声明式 UI，控件为框架自带，非手工绘制 |
| 网卡枚举 | IP Helper API `GetAdaptersAddresses` | 一次调用拿到名称、类型、IP、网关、DNS |
| 配置下发 | `netsh interface ipv4` | Win7 到 Win11 行为一致，兼容性最好 |
| 结果校验 | 重新调用 IP Helper API 比对 | 确保真正生效 |
| Win7 兼容 | `res/win7_compat.c` + 链接器 wrap | 替换 Win8+/Win10+ 专属 API |

### 目录结构

```
ip-switcher/
├── Cargo.toml
├── build.rs                 # 编译 Slint 界面、Win7 兼容层、嵌入清单与图标
├── linker-wrapper.sh        # 64 位链接器包装（前置兼容层）
├── linker-wrapper-32.sh     # 32 位链接器包装
├── build.sh                 # 一键构建脚本
├── .cargo/config.toml       # 交叉编译配置
├── ui/
│   └── app.slint            # 界面定义
├── res/
│   ├── app.rc               # 资源脚本
│   ├── app.manifest         # UAC 管理员 + 高 DPI + 系统版本声明
│   ├── app.ico              # 图标
│   ├── win7_compat.c        # Win7 兼容层（64 位）
│   └── win7_compat32.c      # Win7 兼容层（32 位，stdcall 命名）
└── src/
    ├── main.rs              # 程序入口与事件绑定
    ├── net.rs               # 网卡枚举、配置读写
    ├── store.rs             # 方案数据结构与持久化
    └── util.rs              # 宽字符转换、隐藏执行命令
```

---

## 九、安全说明

- 程序只调用系统自带的 `netsh`，不修改注册表、不写系统目录、不联网
- 所有配置以明文 JSON 存在 exe 同目录或 `%APPDATA%\IPSwitcher\`
- 源码完全开放，可自行审阅与编译
