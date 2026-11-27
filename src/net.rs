//! 网卡枚举、当前配置读取、配置下发与校验

use crate::store::{mask_to_prefix, prefix_to_mask, Profile};
use crate::util::{from_wide_ptr, run_hidden};
use std::ffi::c_void;
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetAdaptersAddresses, GAA_FLAG_INCLUDE_PREFIX, GAA_FLAG_SKIP_ANYCAST,
    GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH,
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
const AF_INET: u32 = 2;
const IF_TYPE_IEEE80211: u32 = 71;

/// 枚举所有已启用（非虚拟回环）的网卡
pub fn list_adapters() -> Vec<Adapter> {
    let mut out = Vec::new();
    unsafe {
        let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_INCLUDE_PREFIX;
        let mut size: u32 = 16 * 1024;
        let mut buf: Vec<u8>;
        loop {
            buf = vec![0u8; size as usize];
            let ret = GetAdaptersAddresses(
                AF_UNSPEC,
                flags,
                std::ptr::null_mut(),
                buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH,
                &mut size,
            );
            if ret == 0 {
                break;
            }
            // ERROR_BUFFER_OVERFLOW = 111
            if ret != 111 || size > 4 * 1024 * 1024 {
                return out;
            }
        }

        let mut cur = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while !cur.is_null() {
            let a = &*cur;
            let name = from_wide_ptr(a.FriendlyName);
            let desc = from_wide_ptr(a.Description);

            // 跳过回环与已禁用网卡
            let is_loopback = a.IfType == 24; // IF_TYPE_SOFTWARE_LOOPBACK
            let enabled = a.OperStatus != 1; // IfOperStatusUp = 1
            let lower = format!("{} {}", name, desc).to_lowercase();
            let virtual_kw = [
                "loopback", "虚拟", "virtual", "vmware", "virtualbox", "vethernet",
                "hyper-v", "tap-", "tunnel", "teredo", "isatap", "bluetooth",
            ];
            let is_virtual = virtual_kw.iter().any(|k| lower.contains(k));

            if !is_loopback && !is_virtual {
                out.push(Adapter {
                    name,
                    desc,
                    up: enabled,
                    wireless: a.IfType == IF_TYPE_IEEE80211,
                });
            }
            cur = a.Next;
        }
    }
    out
}

/// 从网卡读取当前 IPv4 配置
pub fn read_current(adapter_name: &str) -> Option<Profile> {
    let mut p = Profile::new("当前配置");
    let mut found_ip = false;

    unsafe {
        let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_INCLUDE_PREFIX;
        let mut size: u32 = 16 * 1024;
        let mut buf: Vec<u8>;
        loop {
            buf = vec![0u8; size as usize];
            let ret = GetAdaptersAddresses(
                AF_UNSPEC,
                flags,
                std::ptr::null_mut(),
                buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH,
                &mut size,
            );
            if ret == 0 {
                break;
            }
            if ret != 111 {
                return None;
            }
        }

        let mut cur = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while !cur.is_null() {
            let a = &*cur;
            let name = from_wide_ptr(a.FriendlyName);
            if name != adapter_name {
                cur = a.Next;
                continue;
            }

            // 遍历单播地址
            let mut ua = a.FirstUnicastAddress;
            let mut prefix_len: u32 = 24;
            while !ua.is_null() {
                let addr = &*ua;
                let sa = addr.Address.lpSockaddr;
                if !sa.is_null() && (*sa).sa_family == AF_INET as u16 {
                    let sin = &*(sa as *const windows_sys::Win32::Networking::WinSock::SOCKADDR_IN);
                    let ip = std::net::Ipv4Addr::from(u32::from_be(sin.sin_addr.S_un.S_addr));
                    if !found_ip {
                        p.ip = ip.to_string();
                        if addr.OnLinkPrefixLength > 0 && addr.OnLinkPrefixLength <= 32 {
                            prefix_len = addr.OnLinkPrefixLength as u32;
                        }
                        found_ip = true;
                    }
                }
                ua = addr.Next;
            }
            p.mask = prefix_to_mask(prefix_len);

            // 网关
            let mut gw = a.FirstGatewayAddress;
            while !gw.is_null() {
                let g = &*gw;
                let sa = g.Address.lpSockaddr;
                if !sa.is_null() && (*sa).sa_family == AF_INET as u16 {
                    let sin = &*(sa as *const windows_sys::Win32::Networking::WinSock::SOCKADDR_IN);
                    let ip = std::net::Ipv4Addr::from(u32::from_be(sin.sin_addr.S_un.S_addr));
                    if p.gateway.is_empty() {
                        p.gateway = ip.to_string();
                    }
                }
                gw = g.Next;
            }

            // DNS
            let mut dns = a.FirstDnsServerAddress;
            let mut idx = 0;
            while !dns.is_null() {
                let d = &*dns;
                let sa = d.Address.lpSockaddr;
                if !sa.is_null() && (*sa).sa_family == AF_INET as u16 {
                    let sin = &*(sa as *const windows_sys::Win32::Networking::WinSock::SOCKADDR_IN);
                    let ip = std::net::Ipv4Addr::from(u32::from_be(sin.sin_addr.S_un.S_addr));
                    let s = ip.to_string();
                    if idx == 0 {
                        p.dns1 = s;
                    } else if idx == 1 {
                        p.dns2 = s;
                    }
                    idx += 1;
                }
                dns = d.Next;
            }
            return Some(p);
        }
    }
    let _: *mut c_void = std::ptr::null_mut();
    None
}

/// 把方案应用到网卡，返回提示信息
pub fn apply(profile: &Profile, adapter: &str) -> Result<String, String> {
    let iface = adapter.trim();
    if iface.is_empty() {
        return Err("请先选择要配置的网卡".into());
    }

    // 校验
    profile.validate()?;

    let mut logs: Vec<String> = Vec::new();

    if profile.dhcp {
        // 自动获取 IP
        let (c1, o1) = run_hidden(&format!(
            "netsh interface ipv4 set address name=\"{}\" source=dhcp",
            iface
        ));
        logs.push(filter(&o1));
        if c1 != 0 {
            return Err(format!("设置自动获取 IP 失败：{}", filter(&o1)));
        }
        // 自动获取 DNS
        let (_, o2) = run_hidden(&format!(
            "netsh interface ipv4 set dnsservers name=\"{}\" source=dhcp",
            iface
        ));
        logs.push(filter(&o2));
    } else {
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

        let cmd = format!(
            "netsh interface ipv4 set address name=\"{}\" static {}",
            iface, addr_part
        );
        let (c1, o1) = run_hidden(&cmd);
        logs.push(filter(&o1));
        if c1 != 0 {
            return Err(format!(
                "设置 IP 失败：{}",
                explain(&filter(&o1), c1)
            ));
        }

        // DNS
        if !profile.dns1.trim().is_empty() {
            let (c2, o2) = run_hidden(&format!(
                "netsh interface ipv4 set dnsservers name=\"{}\" source=static address={} register=primary",
                iface,
                profile.dns1.trim()
            ));
            logs.push(filter(&o2));
            if c2 != 0 {
                return Err(format!("设置首选 DNS 失败：{}", filter(&o2)));
            }
            if !profile.dns2.trim().is_empty() {
                let (c3, o3) = run_hidden(&format!(
                    "netsh interface ipv4 add dnsservers name=\"{}\" address={} index=2",
                    iface,
                    profile.dns2.trim()
                ));
                logs.push(filter(&o3));
                if c3 != 0 {
                    return Err(format!("设置备用 DNS 失败：{}", filter(&o3)));
                }
            }
        }
    }

    // 二次校验
    std::thread::sleep(std::time::Duration::from_millis(600));
    match verify(profile, iface) {
        Ok(true) => Ok(format!("已切换到「{}」", profile.name)),
        Ok(false) => Ok(format!(
            "命令已执行，但读取到的配置与预期不一致，请刷新确认。\n{}",
            logs.join("\n")
        )),
        Err(e) => Ok(format!("已执行，校验时出错：{}", e)),
    }
}

/// 校验实际配置是否与期望一致
fn verify(profile: &Profile, adapter: &str) -> Result<bool, String> {
    let cur = read_current(adapter).ok_or("读取网卡配置失败")?;
    if profile.dhcp {
        return Ok(true);
    }
    if cur.ip != profile.ip.trim() {
        return Ok(false);
    }
    if !profile.gateway.trim().is_empty() && cur.gateway != profile.gateway.trim() {
        return Ok(false);
    }
    if !profile.dns1.trim().is_empty() && cur.dns1 != profile.dns1.trim() {
        return Ok(false);
    }
    Ok(true)
}

/// 过滤 netsh 输出的噪音行
fn filter(s: &str) -> String {
    s.lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty() && !l.starts_with("确定") && !l.starts_with("Ok."))
        .collect::<Vec<_>>()
        .join(" ")
}

fn explain(out: &str, code: i32) -> String {
    let lower = out.to_lowercase();
    if lower.contains("找不到") || lower.contains("not find") || lower.contains("没有与指定模式匹配") {
        return format!("找不到指定的网卡「{}」，请重新选择", out);
    }
    if lower.contains("拒绝访问") || lower.contains("access is denied") {
        return "权限不足，请以管理员身份运行本程序".to_string();
    }
    if lower.contains("文件名、目录名或卷标") {
        return format!("网卡名称无效：{}", out);
    }
    if out.is_empty() {
        return format!("netsh 返回错误码 {}", code);
    }
    out.to_string()
}
