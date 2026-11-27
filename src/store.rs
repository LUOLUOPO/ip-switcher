//! 配置方案的持久化存储

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

/// 一套 IPv4 配置方案
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Profile {
    /// 稳定标识，用于 UI 列表选中
    pub id: String,
    /// 用户自定义名称
    pub name: String,
    /// 绑定的网卡名称（空表示切换时再选）
    #[serde(default)]
    pub adapter: String,
    /// 是否自动获取（DHCP）
    #[serde(default)]
    pub dhcp: bool,
    #[serde(default)]
    pub ip: String,
    /// 子网掩码，如 255.255.255.0
    #[serde(default)]
    pub mask: String,
    #[serde(default)]
    pub gateway: String,
    /// 首选 DNS
    #[serde(default)]
    pub dns1: String,
    /// 备用 DNS
    #[serde(default)]
    pub dns2: String,
}

impl Profile {
    pub fn new(name: &str) -> Self {
        Self {
            id: gen_id(),
            name: name.to_string(),
            adapter: String::new(),
            dhcp: false,
            ip: String::new(),
            mask: "255.255.255.0".to_string(),
            gateway: String::new(),
            dns1: String::new(),
            dns2: String::new(),
        }
    }

    /// 校验字段是否合法，返回错误信息
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("方案名称不能为空".into());
        }
        if self.dhcp {
            return Ok(());
        }
        if self.ip.trim().is_empty() {
            return Err("IP 地址不能为空".into());
        }
        if !is_ipv4(&self.ip) {
            return Err(format!("IP 地址格式不正确：{}", self.ip));
        }
        if !is_mask(&self.mask) {
            return Err(format!("子网掩码格式不正确：{}", self.mask));
        }
        if !self.gateway.trim().is_empty() {
            if !is_ipv4(&self.gateway) {
                return Err(format!("网关格式不正确：{}", self.gateway));
            }
            if !same_subnet(&self.ip, &self.mask, &self.gateway) {
                return Err(format!(
                    "网关 {} 不在 IP {} / {} 的同一网段内",
                    self.gateway, self.ip, self.mask
                ));
            }
        }
        if !self.dns1.trim().is_empty() && !is_ipv4(&self.dns1) {
            return Err(format!("首选 DNS 格式不正确：{}", self.dns1));
        }
        if !self.dns2.trim().is_empty() && !is_ipv4(&self.dns2) {
            return Err(format!("备用 DNS 格式不正确：{}", self.dns2));
        }
        Ok(())
    }
}

/// 生成一个简单唯一 id
pub fn gen_id() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let n = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{:x}", n)
}

pub fn is_ipv4(s: &str) -> bool {
    let parts: Vec<&str> = s.trim().split('.').collect();
    if parts.len() != 4 {
        return false;
    }
    parts.iter().all(|p| {
        if p.is_empty() || p.len() > 3 || !p.chars().all(|c| c.is_ascii_digit()) {
            return false;
        }
        p.parse::<u32>().map(|v| v <= 255).unwrap_or(false)
    })
}

/// 校验是否是合法的子网掩码（连续 1 后跟连续 0）
pub fn is_mask(s: &str) -> bool {
    if !is_ipv4(s) {
        return false;
    }
    let v = ip_to_u32(s);
    let inv = !v;
    inv == 0 || (inv & (inv + 1)) == 0
}

pub fn ip_to_u32(s: &str) -> u32 {
    let mut v: u32 = 0;
    for p in s.trim().split('.') {
        v = (v << 8) | p.parse::<u32>().unwrap_or(0);
    }
    v
}

pub fn u32_to_ip(v: u32) -> String {
    format!("{}.{}.{}.{}", v >> 24, (v >> 16) & 255, (v >> 8) & 255, v & 255)
}

/// IP 与网关是否在同一子网
fn same_subnet(ip: &str, mask: &str, gw: &str) -> bool {
    let m = ip_to_u32(mask);
    (ip_to_u32(ip) & m) == (ip_to_u32(gw) & m)
}

/// 掩码位数转点分十进制：255.255.255.0 -> 24
pub fn mask_to_prefix(mask: &str) -> u32 {
    ip_to_u32(mask).count_ones()
}

/// 前缀长度转掩码
pub fn prefix_to_mask(p: u32) -> String {
    let v = if p == 0 { 0 } else { !0u32 << (32 - p.min(32)) };
    u32_to_ip(v)
}

// ---------- 存储路径 ----------

/// 配置目录：优先 exe 所在目录（便携），不可写时退到 %APPDATA%
pub fn config_dir() -> PathBuf {
    if let Some(exe_dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
    {
        let probe = exe_dir.join(".write_test");
        if fs::write(&probe, b"t").is_ok() {
            let _ = fs::remove_file(&probe);
            return exe_dir;
        }
    }
    let appdata = std::env::var("APPDATA").unwrap_or_else(|_| ".".to_string());
    let dir = PathBuf::from(appdata).join("IPSwitcher");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn config_path() -> PathBuf {
    config_dir().join("profiles.json")
}

// ---------- 读写 ----------

#[derive(Serialize, Deserialize, Default)]
pub struct Store {
    #[serde(default)]
    pub profiles: Vec<Profile>,
    /// 上次选中的方案 id
    #[serde(default)]
    pub last_selected: String,
    /// 上次选中的网卡
    #[serde(default)]
    pub last_adapter: String,
}

impl Store {
    pub fn load() -> Self {
        let path = config_path();
        match fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) -> Result<(), String> {
        let path = config_path();
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        fs::write(&path, text).map_err(|e| format!("保存失败：{}", e))
    }
}
