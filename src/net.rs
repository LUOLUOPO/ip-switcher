//! 网卡枚举、当前配置读取、配置下发与校验
//!
//! 设计要点：
//!   - 网卡枚举与「当前配置」读取用 GetAdaptersAddresses（能拿到友好名称、
//!     DNS 列表、操作状态）。
//!   - DHCP 状态必须另外问 GetAdaptersInfo（它的 DhcpEnabled 字段是唯一可靠来源，
//!     GetAdaptersAddresses 没有直接暴露 v4 DHCP 是否启用）。
//!   - 配置下发统一走 netsh，并在切换静态<->DHCP 前后做完整清理，
//!     避免上一套配置（尤其是 DNS）残留在网卡上。

use crate::store::{mask_to_prefix, prefix_to_mask, Profile};
use crate::util::{from_ansi_buf, from_ansi_ptr, from_wide_ptr, run_hidden, run_hidden_timeout};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetAdaptersAddresses, GetAdaptersInfo, GAA_FLAG_INCLUDE_PREFIX, GAA_FLAG_SKIP_ANYCAST,
    GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH, IP_ADAPTER_INFO, IP_ADDR_STRING,
};

/// 一块网卡
#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct Adapter {
    /// 友好名称，例如「以太网」「WLAN」
    pub name: String,
    /// 网卡描述，例如「Intel(R) Ethernet Connection」
    pub desc: String,
    /// 是否已连接
    pub up: bool,
    /// 是否为无线网卡
    pub wireless: bool,
}

const AF_UNSPEC: u32 = 0;
const AF_INET: u16 = 2;
const IF_TYPE_IEEE80211: u32 = 71;

/// 枚举所有已启用（非虚拟回环）的网卡
pub fn list_adapters() -> Vec<Adapter> {
    let mut out = Vec::new();
    let Some(buf) = fetch_adapters() else {
        return out;
    };

    unsafe {
        let mut cur = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while !cur.is_null() {
            let a = &*cur;
            let name = from_wide_ptr(a.FriendlyName);
            let desc = from_wide_ptr(a.Description);

            let is_loopback = a.IfType == 24; // IF_TYPE_SOFTWARE_LOOPBACK
            let lower = format!("{} {}", name, desc).to_lowercase();
            let virtual_kw = [
                "loopback",
                "虚拟",
                "virtual",
                "vmware",
                "virtualbox",
                "vethernet",
                "hyper-v",
                "tap-",
                "tunnel",
                "teredo",
                "isatap",
                "bluetooth",
            ];
            let is_virtual = virtual_kw.iter().any(|k| lower.contains(k));

            if !is_loopback && !is_virtual {
                out.push(Adapter {
                    name,
                    desc,
                    up: a.OperStatus == 1, // IfOperStatusUp
                    wireless: a.IfType == IF_TYPE_IEEE80211,
                });
            }
            cur = a.Next;
        }
    }
    out
}

/// 调用 GetAdaptersAddresses 拉一轮数据
fn fetch_adapters() -> Option<Vec<u8>> {
    unsafe {
        let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_INCLUDE_PREFIX;
        let mut size: u32 = 16 * 1024;
        loop {
            let mut buf = vec![0u8; size as usize];
            let ret = GetAdaptersAddresses(
                AF_UNSPEC,
                flags,
                std::ptr::null_mut(),
                buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH,
                &mut size,
            );
            if ret == 0 {
                return Some(buf);
            }
            // ERROR_BUFFER_OVERFLOW = 111，按返回的 size 重新分配
            if ret != 111 || size > 8 * 1024 * 1024 {
                return None;
            }
        }
    }
}

/// 调用 GetAdaptersInfo 拉一轮数据（用于取 DHCP 状态）
fn fetch_adapters_info() -> Option<Vec<u8>> {
    unsafe {
        let mut size: u32 = 16 * 1024;
        loop {
            let mut buf = vec![0u8; size as usize];
            let ret = GetAdaptersInfo(buf.as_mut_ptr() as *mut IP_ADAPTER_INFO, &mut size);
            if ret == 0 {
                return Some(buf);
            }
            if ret != 111 || size > 8 * 1024 * 1024 {
                return None;
            }
        }
    }
}

/// 获取指定网卡的 DHCP 启用状态（按友好名称解析 GUID 后查询）
fn is_dhcp_enabled(adapter_name: &str) -> bool {
    let Some(guid) = adapter_guid(adapter_name) else {
        return false;
    };
    dhcp_by_guid(&guid).map(|(enabled, _)| enabled).unwrap_or(false)
}

/// 按 GUID 查 DHCP 状态，返回 (是否启用, DHCP 服务器地址)
fn dhcp_by_guid(guid: &str) -> Option<(bool, String)> {
    let buf = fetch_adapters_info()?;
    unsafe {
        let mut cur = buf.as_ptr() as *const IP_ADAPTER_INFO;
        while !cur.is_null() {
            let a = &*cur;
            if from_ansi_buf(&a.AdapterName) == guid {
                let enabled = a.DhcpEnabled != 0;
                let server = read_ip_string(&a.DhcpServer);
                return Some((enabled, server));
            }
            cur = a.Next;
        }
    }
    None
}

/// 读取 IP_ADDR_STRING 里的地址（忽略 0.0.0.0）
unsafe fn read_ip_string(s: &IP_ADDR_STRING) -> String {
    let raw = from_ansi_buf(&s.IpAddress.String);
    if raw.is_empty() || raw == "0.0.0.0" {
        String::new()
    } else {
        raw
    }
}

/// 网卡友好名称 -> 适配器 GUID（ANSI，形如 {XXXXXXXX-XXXX-...}）
fn adapter_guid(friendly_name: &str) -> Option<String> {
    let buf = fetch_adapters()?;
    unsafe {
        let mut cur = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while !cur.is_null() {
            let a = &*cur;
            if from_wide_ptr(a.FriendlyName) == friendly_name {
                return Some(from_ansi_ptr(a.AdapterName as *const i8));
            }
            cur = a.Next;
        }
    }
    None
}

/// 构造 netsh 的 name 参数
///
/// 注意：netsh interface ipv4 的 name 参数在多网卡环境下**不接受纯数字索引**，
/// 系统会把它当成网卡名称去匹配，匹配不到就报「一个或多个参数有误」。
/// 这是「单网卡有时能成功、双网卡必然失败」的根因之一。
/// 因此这里统一用带引号的网卡名称，并把名称里的双引号剥掉。
fn iface_arg(adapter: &str) -> String {
    format!("\"{}\"", adapter.replace('"', ""))
}


/// 从网卡读取当前完整的 IPv4 配置
///
/// 返回的信息包含：IP、掩码、网关、DNS、以及**是否处于 DHCP 模式**。
/// DHCP 状态此前缺失，导致「读取当前网卡配置」总是得到静态方案，
/// 用户拿到的是不完整的数据。
pub fn read_current(adapter_name: &str) -> Option<Profile> {
    let buf = fetch_adapters()?;
    let mut p = Profile::new("当前配置");
    p.adapter = adapter_name.to_string();

    let mut found = false;

    unsafe {
        let mut cur = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while !cur.is_null() {
            let a = &*cur;
            let name = from_wide_ptr(a.FriendlyName);
            if name != adapter_name {
                cur = a.Next;
                continue;
            }
            found = true;

            // ---- 单播地址 ----
            let mut ua = a.FirstUnicastAddress;
            let mut got_ip: Option<(String, u32)> = None;
            while !ua.is_null() {
                let addr = &*ua;
                let sa = addr.Address.lpSockaddr;
                if !sa.is_null() && (*sa).sa_family == AF_INET {
                    let sin = &*(sa as *const windows_sys::Win32::Networking::WinSock::SOCKADDR_IN);
                    let ip = std::net::Ipv4Addr::from(u32::from_be(sin.sin_addr.S_un.S_addr));
                    let s = ip.to_string();
                    // 优先取非 169.254 的地址
                    let is_linklocal = s.starts_with("169.254.");
                    if got_ip.is_none() || (got_ip.as_ref().unwrap().0.starts_with("169.254.") && !is_linklocal) {
                        let plen = if addr.OnLinkPrefixLength <= 32 {
                            addr.OnLinkPrefixLength as u32
                        } else {
                            24
                        };
                        got_ip = Some((s, plen));
                    }
                }
                ua = addr.Next;
            }
            if let Some((ip, plen)) = got_ip {
                p.ip = ip;
                p.mask = prefix_to_mask(plen);
            } else {
                // 没拿到地址：掩码留空，交给 DHCP 状态判定
                p.mask = String::new();
            }

            // ---- 网关 ----
            let mut gateway = String::new();
            let mut gw = a.FirstGatewayAddress;
            while !gw.is_null() {
                let g = &*gw;
                let sa = g.Address.lpSockaddr;
                if !sa.is_null() && (*sa).sa_family == AF_INET {
                    let sin = &*(sa as *const windows_sys::Win32::Networking::WinSock::SOCKADDR_IN);
                    let ip = std::net::Ipv4Addr::from(u32::from_be(sin.sin_addr.S_un.S_addr));
                    if gateway.is_empty() {
                        gateway = ip.to_string();
                    }
                }
                gw = g.Next;
            }
            p.gateway = gateway;

            // ---- DNS（收集全部，取前两个 IPv4）----
            let mut dnss: Vec<String> = Vec::new();
            let mut dns = a.FirstDnsServerAddress;
            while !dns.is_null() {
                let d = &*dns;
                let sa = d.Address.lpSockaddr;
                if !sa.is_null() && (*sa).sa_family == AF_INET {
                    let sin = &*(sa as *const windows_sys::Win32::Networking::WinSock::SOCKADDR_IN);
                    let ip = std::net::Ipv4Addr::from(u32::from_be(sin.sin_addr.S_un.S_addr));
                    let s = ip.to_string();
                    if !s.starts_with("127.") && !dnss.contains(&s) {
                        dnss.push(s);
                    }
                }
                dns = d.Next;
            }
            p.dns1 = dnss.first().cloned().unwrap_or_default();
            p.dns2 = dnss.get(1).cloned().unwrap_or_default();

            // ---- DHCP 状态 ----
            p.dhcp = is_dhcp_enabled(adapter_name);

            // DHCP 模式下 ip/mask/gateway 是租约获得的，读取时也照实反映，
            // 但方案本身应标记为自动获取。
            break;
        }
    }

    if found {
        Some(p)
    } else {
        None
    }
}

/// 把方案应用到网卡，返回提示信息
pub fn apply(profile: &Profile, adapter: &str) -> Result<String, String> {
    let iface = adapter.trim();
    if iface.is_empty() {
        return Err("请先选择要配置的网卡".into());
    }
    profile.validate()?;

    let mut logs: Vec<String> = Vec::new();

    if profile.dhcp {
        apply_dhcp(iface, &mut logs)?;
    } else {
        apply_static(profile, iface, &mut logs)?;
    }

    // 回读校验。DHCP 拿租约需要时间（通常 1-5 秒，网络繁忙时更久），
    // 所以这里轮询重试，而不是睡固定时长后只查一次——否则刚切完就校验
    // 必然读到"还没有 IP"，会误报成失败。
    // 静态配置立即生效，查 3 次即可；DHCP 要等租约，给足 12 次（约 8 秒）。
    let max_attempts = if profile.dhcp { 12 } else { 3 };
    let mut verified = false;
    let mut last_err: Option<String> = None;
    for attempt in 0..max_attempts {
        std::thread::sleep(std::time::Duration::from_millis(if attempt == 0 { 300 } else { 700 }));
        match verify(profile, iface) {
            Ok(true) => {
                verified = true;
                break;
            }
            Ok(false) => continue,
            Err(e) => {
                last_err = Some(e);
                continue;
            }
        }
    }

    // DHCP 模式下即使暂时没拿到地址，命令成功也说明已切换过去，
    // 只是租约还在协商中，不应判为失败。
    if !verified && profile.dhcp {
        if let Some(e) = last_err {
            return Ok(format!("已切换到「{}」（租约协商中，稍后刷新查看）。{}", profile.name, e));
        }
        return Ok(format!("已切换到「{}」，正在获取地址，稍候会自动完成。", profile.name));
    }

    match Ok::<bool, String>(verified) {
        Ok(true) => Ok(format!("已切换到「{}」", profile.name)),
        Ok(false) => {
            let detail = logs
                .iter()
                .filter(|s| !s.is_empty())
                .cloned()
                .collect::<Vec<_>>()
                .join(" | ");
            Ok(format!(
                "命令已执行，但回读结果与预期不一致，请点刷新确认。{}",
                if detail.is_empty() {
                    String::new()
                } else {
                    format!("\n详情：{}", detail)
                }
            ))
        }
        Err(e) => Ok(format!("已执行，但校验时读取失败：{}", e)),
    }
}

/// 切换到 DHCP
///
/// 多网卡（以太网 + WiFi）场景下会踩到的两个坑：
///   1. 网卡上残留静态 DNS 时，set address source=dhcp 会返回「参数有误」
///   2. 另一块网卡正在 DHCP 租约期内时，ipconfig /renew 会等所有网卡应答，
///      容易卡住甚至超时，看起来像"切换失败"
/// 因此这里：先清 DNS -> 切地址 -> 失败则清网关重试 -> 只为目标网卡刷租约
fn apply_dhcp(iface: &str, logs: &mut Vec<String>) -> Result<(), String> {
    let arg = iface_arg(iface);

    // 1) 清掉静态 DNS（否则 set address 极易报参数错误）
    let (_, o) = run_hidden(&format!(
        "netsh interface ipv4 delete dnsservers name={} address=all",
        arg
    ));
    logs.push(filter(&o));

    // 2) 切地址到 DHCP
    let (c1, o1) = run_hidden(&format!(
        "netsh interface ipv4 set address name={} source=dhcp",
        arg
    ));
    logs.push(filter(&o1));

    // 3) 失败则清网关后重试一次
    if c1 != 0 {
        let (_, og) = run_hidden(&format!(
            "netsh interface ipv4 delete address name={} gateway=all",
            arg
        ));
        logs.push(filter(&og));

        let (c2, o2) = run_hidden(&format!(
            "netsh interface ipv4 set address name={} source=dhcp",
            arg
        ));
        logs.push(filter(&o2));

        if c2 != 0 {
            return Err(format!(
                "切换为自动获取失败。\n原始信息：{}",
                explain(&format!("{} {}", filter(&o1), filter(&o2)), c2)
            ));
        }
    }

    // 4) DNS 也设为自动获取
    let (_, o2) = run_hidden(&format!(
        "netsh interface ipv4 set dnsservers name={} source=dhcp",
        arg
    ));
    logs.push(filter(&o2));

    // 5) 刷新这块网卡的租约。
    //    set address source=dhcp 之后 DHCP 客户端本就会自动发起 Discover，
    //    ipconfig /renew 只是加速。而它在多网卡环境下可能阻塞很久
    //    （要等所有网卡应答），所以这里**不在主流程里同步等待**：
    //    只在命令快速返回时记录结果，超时直接忽略，不影响切换结论。
    // 超时设为 8 秒：足够处理通常情况，又不会让用户干等
    let (cr, or) = run_hidden_timeout(
        &format!("ipconfig /renew \"{}\"", iface.replace('"', "")),
        8_000,
    );
    if cr == crate::util::TIMEOUT_CODE {
        logs.push("(租约刷新超时，系统会自动续租)".to_string());
    } else if cr != 0 {
        logs.push(format!("(租约刷新未完成) {}", filter(&or)));
    }

    Ok(())
}

/// 切换到静态 IP
fn apply_static(profile: &Profile, iface: &str, logs: &mut Vec<String>) -> Result<(), String> {
    let prefix = mask_to_prefix(&profile.mask);
    let addr_part = if profile.gateway.trim().is_empty() {
        format!("address={}/{}", profile.ip.trim(), prefix)
    } else {
        format!(
            "address={}/{} gateway={}",
            profile.ip.trim(),
            prefix,
            profile.gateway.trim()
        )
    };

    let arg = iface_arg(iface);
    let (c1, o1) = run_hidden(&format!(
        "netsh interface ipv4 set address name={} static {}",
        arg, addr_part
    ));
    logs.push(filter(&o1));
    if c1 != 0 {
        return Err(format!("设置 IP 失败：{}", explain(&filter(&o1), c1)));
    }

    // DNS：无论方案里有没有 DNS，都要先清空旧值，避免残留上一套配置。
    // 做法：先删掉所有 DNS 服务器，再按需写入。
    let (_, o_clear) = run_hidden(&format!(
        "netsh interface ipv4 delete dnsservers name={} address=all",
        arg
    ));
    logs.push(filter(&o_clear));

    if !profile.dns1.trim().is_empty() {
        let (c2, o2) = run_hidden(&format!(
            "netsh interface ipv4 set dnsservers name={} source=static address={} register=primary",
            arg,
            profile.dns1.trim()
        ));
        logs.push(filter(&o2));
        if c2 != 0 {
            return Err(format!("设置首选 DNS 失败：{}", filter(&o2)));
        }

        if !profile.dns2.trim().is_empty() {
            let (c3, o3) = run_hidden(&format!(
                "netsh interface ipv4 add dnsservers name={} address={} index=2",
                arg,
                profile.dns2.trim()
            ));
            logs.push(filter(&o3));
            if c3 != 0 {
                return Err(format!("设置备用 DNS 失败：{}", filter(&o3)));
            }
        }
    }

    Ok(())
}

/// 校验实际配置是否与期望一致
fn verify(profile: &Profile, adapter: &str) -> Result<bool, String> {
    let cur = read_current(adapter).ok_or("读取网卡配置失败")?;

    if profile.dhcp {
        // DHCP 模式下只校验「确实处于 DHCP 状态」
        return Ok(cur.dhcp);
    }

    if cur.dhcp {
        return Ok(false);
    }
    if cur.ip != profile.ip.trim() {
        return Ok(false);
    }
    if !profile.gateway.trim().is_empty() && cur.gateway != profile.gateway.trim() {
        return Ok(false);
    }
    // DNS 必须完全一致：期望为空时实际也必须为空
    if cur.dns1 != profile.dns1.trim() {
        return Ok(false);
    }
    if cur.dns2 != profile.dns2.trim() {
        return Ok(false);
    }
    Ok(true)
}

/// 过滤 netsh 输出的噪音行
fn filter(s: &str) -> String {
    s.lines()
        .map(|l| l.trim())
        .filter(|l| {
            !l.is_empty()
                && !l.starts_with("确定")
                && !l.starts_with("Ok.")
                && !l.starts_with("确认")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn explain(out: &str, code: i32) -> String {
    let lower = out.to_lowercase();
    if lower.contains("找不到") || lower.contains("not find") || lower.contains("没有与指定模式匹配") {
        return format!("找不到指定的网卡，请点「刷新」重新选择。原始信息：{}", out);
    }
    if lower.contains("拒绝访问") || lower.contains("access is denied") {
        return "权限不足，请以管理员身份运行本程序".to_string();
    }
    if lower.contains("一个或多个参数") || lower.contains("one or more parameters") {
        return format!(
            "参数被系统拒绝，通常是网卡上残留的旧网关或旧 DNS 导致，请重试；若持续失败可用「自动获取」切换一次再切回。原始信息：{}",
            out
        );
    }
    if out.is_empty() {
        return format!("netsh 返回错误码 {}", code);
    }
    out.to_string()
}