//! IP 配置切换器 —— 程序入口
#![windows_subsystem = "windows"]

mod net;
mod store;
mod util;

use slint::{ModelRc, VecModel};
use std::cell::RefCell;
use std::rc::Rc;

slint::include_modules!();

/// 应用全局状态
struct AppState {
    store: store::Store,
    adapters: Vec<net::Adapter>,
}

thread_local! {
    static STATE: RefCell<Option<AppState>> = RefCell::new(None);
}

fn main() -> Result<(), slint::PlatformError> {
    let window = AppWindow::new()?;

    // 初始化状态
    let loaded = store::Store::load();
    let has_profiles = !loaded.profiles.is_empty();
    let adapters = net::list_adapters();
    STATE.with(|s| {
        *s.borrow_mut() = Some(AppState {
            store: loaded,
            adapters: adapters.clone(),
        });
    });

    setup_adapters(&window);
    setup_profiles(&window);
    setup_events(&window);

    // 恢复上次选中的方案
    let (last_idx, last_adapter) = STATE.with(|s| {
        let b = s.borrow();
        let st = b.as_ref().unwrap();
        let idx = st
            .store
            .profiles
            .iter()
            .position(|p| p.id == st.store.last_selected)
            .map(|i| i as i32)
            .unwrap_or(-1);
        (idx, st.store.last_adapter.clone())
    });

    if let Some(pos) = adapters.iter().position(|a| a.name == last_adapter) {
        let _ = pos;
    }

    if last_idx >= 0 {
        select_profile(&window, last_idx);
    } else if has_profiles {
        select_profile(&window, 0);
    } else {
        clear_form(&window);
    }

    update_status(&window, "就绪", false);
    refresh_current(&window);

    window.run()
}

/// 填充网卡下拉框
fn setup_adapters(window: &AppWindow) {
    let names: Vec<slint::SharedString> = STATE.with(|s| {
        s.borrow()
            .as_ref()
            .unwrap()
            .adapters
            .iter()
            .map(|a| slint::SharedString::from(a.name.as_str()))
            .collect()
    });

    let model = Rc::new(VecModel::from(names));
    window.set_adapters(ModelRc::from(model));

    // 默认选中
    let (_default_idx, default_name) = STATE.with(|s| {
        let b = s.borrow();
        let st = b.as_ref().unwrap();
        // 优先上次的，其次第一个已连接的
        if let Some(i) = st.adapters.iter().position(|a| a.name == st.store.last_adapter) {
            return (i as i32, st.adapters[i].name.clone());
        }
        if let Some(i) = st.adapters.iter().position(|a| a.up) {
            return (i as i32, st.adapters[i].name.clone());
        }
        if st.adapters.is_empty() {
            (-1, String::new())
        } else {
            (0, st.adapters[0].name.clone())
        }
    });

    window.set_current_adapter(slint::SharedString::from(default_name));
}

/// 填充方案列表
fn setup_profiles(window: &AppWindow) {
    let items: Vec<ProfileItem> = STATE.with(|s| {
        let b = s.borrow();
        let st = b.as_ref().unwrap();
        st.store
            .profiles
            .iter()
            .map(|p| ProfileItem {
                id: slint::SharedString::from(p.id.as_str()),
                name: slint::SharedString::from(p.name.as_str()),
                summary: slint::SharedString::from(summary_of(p).as_str()),
                is_dhcp: p.dhcp,
            })
            .collect()
    });

    let model = Rc::new(VecModel::from(items));
    window.set_profiles(ModelRc::from(model));
}

fn summary_of(p: &store::Profile) -> String {
    if p.dhcp {
        "自动获取 (DHCP)".to_string()
    } else {
        let ip = if p.ip.is_empty() { "未设置".to_string() } else { p.ip.clone() };
        let mask = store::mask_to_prefix(&p.mask);
        if p.gateway.is_empty() {
            format!("{} / {}", ip, mask)
        } else {
            format!("{} / {}  网关 {}", ip, mask, p.gateway)
        }
    }
}

/// 清空表单
fn clear_form(window: &AppWindow) {
    window.set_selected_index(-1);
    window.set_edit_name(slint::SharedString::from(""));
    window.set_edit_ip(slint::SharedString::from(""));
    window.set_edit_mask(slint::SharedString::from("255.255.255.0"));
    window.set_edit_gateway(slint::SharedString::from(""));
    window.set_edit_dns1(slint::SharedString::from(""));
    window.set_edit_dns2(slint::SharedString::from(""));
    window.set_edit_dhcp(false);
}

/// 选中某个方案并填充表单
fn select_profile(window: &AppWindow, idx: i32) {
    if idx < 0 {
        clear_form(window);
        return;
    }
    let p = STATE.with(|s| {
        let b = s.borrow();
        b.as_ref()
            .unwrap()
            .store
            .profiles
            .get(idx as usize)
            .cloned()
    });
    if let Some(p) = p {
        window.set_selected_index(idx);
        window.set_edit_name(slint::SharedString::from(p.name.as_str()));
        window.set_edit_ip(slint::SharedString::from(p.ip.as_str()));
        window.set_edit_mask(slint::SharedString::from(p.mask.as_str()));
        window.set_edit_gateway(slint::SharedString::from(p.gateway.as_str()));
        window.set_edit_dns1(slint::SharedString::from(p.dns1.as_str()));
        window.set_edit_dns2(slint::SharedString::from(p.dns2.as_str()));
        window.set_edit_dhcp(p.dhcp);
    }
}

/// 用表单内容更新当前选中方案对象（若未选中则新建）
fn collect_form(window: &AppWindow) -> store::Profile {
    let mut p = store::Profile::new(window.get_edit_name().as_str());
    p.name = window.get_edit_name().to_string();
    p.ip = window.get_edit_ip().to_string().trim().to_string();
    p.mask = window.get_edit_mask().to_string().trim().to_string();
    p.gateway = window.get_edit_gateway().to_string().trim().to_string();
    p.dns1 = window.get_edit_dns1().to_string().trim().to_string();
    p.dns2 = window.get_edit_dns2().to_string().trim().to_string();
    p.dhcp = window.get_edit_dhcp();
    p.adapter = window.get_current_adapter().to_string();
    p
}

fn update_status(window: &AppWindow, text: &str, is_error: bool) {
    window.set_status_text(slint::SharedString::from(text));
    window.set_status_color(if is_error {
        slint::Color::from_rgb_u8(220, 38, 38)
    } else {
        slint::Color::from_rgb_u8(107, 114, 128)
    });
}

fn update_status_ok(window: &AppWindow, text: &str) {
    window.set_status_text(slint::SharedString::from(text));
    window.set_status_color(slint::Color::from_rgb_u8(5, 150, 105));
}

/// 读取并展示当前网卡配置
fn refresh_current(window: &AppWindow) {
    let adapter = window.get_current_adapter().to_string();
    if adapter.is_empty() {
        window.set_current_summary(slint::SharedString::from("未选择网卡"));
        return;
    }
    match net::read_current(&adapter) {
        Some(p) => {
            let mut s = String::new();

            // 标明获取方式，这是判断「当前是什么模式」最直接的信息
            s.push_str(if p.dhcp { "自动获取" } else { "静态" });

            if p.ip.is_empty() {
                s.push_str("　未获取到 IPv4 地址");
            } else {
                let mask = store::mask_to_prefix(&p.mask);
                s.push_str(&format!("　{} / {}", p.ip, mask));
                if !p.gateway.is_empty() {
                    s.push_str(&format!("　网关 {}", p.gateway));
                }
                if !p.dns1.is_empty() {
                    s.push_str(&format!("　DNS {}", p.dns1));
                    if !p.dns2.is_empty() {
                        s.push_str(&format!(", {}", p.dns2));
                    }
                } else {
                    s.push_str("　无 DNS");
                }
            }
            window.set_current_summary(slint::SharedString::from(s));
        }
        None => window.set_current_summary(slint::SharedString::from("读取失败")),
    }
}

/// 绑定所有事件
fn setup_events(window: &AppWindow) {
    // 刷新网卡列表
    let w = window.as_weak();
    window.on_refresh_adapters(move || {
        if let Some(w) = w.upgrade() {
            let adapters = net::list_adapters();
            let names: Vec<slint::SharedString> = adapters
                .iter()
                .map(|a| slint::SharedString::from(a.name.as_str()))
                .collect();
            STATE.with(|s| {
                if let Some(st) = s.borrow_mut().as_mut() {
                    st.adapters = adapters.clone();
                }
            });
            let model = Rc::new(VecModel::from(names));
            w.set_adapters(ModelRc::from(model));
            if !adapters.is_empty() && w.get_current_adapter().is_empty() {
                w.set_current_adapter(slint::SharedString::from(adapters[0].name.as_str()));
            }
            refresh_current(&w);
            update_status_ok(&w, &format!("已刷新，发现 {} 块网卡", adapters.len()));
        }
    });

    // 切换网卡
    let w = window.as_weak();
    window.on_adapter_picked(move |name| {
        if let Some(w) = w.upgrade() {
            w.set_current_adapter(name.clone());
            STATE.with(|s| {
                if let Some(st) = s.borrow_mut().as_mut() {
                    st.store.last_adapter = name.to_string();
                    let _ = st.store.save();
                }
            });
            refresh_current(&w);
        }
    });

    // 选中方案
    let w = window.as_weak();
    window.on_profile_picked(move |idx| {
        if let Some(w) = w.upgrade() {
            select_profile(&w, idx);
            STATE.with(|s| {
                let mut b = s.borrow_mut();
                if let Some(st) = b.as_mut() {
                    if let Some(p) = st.store.profiles.get(idx as usize) {
                        st.store.last_selected = p.id.clone();
                        let _ = st.store.save();
                    }
                }
            });
        }
    });

    // 新建方案
    let w = window.as_weak();
    window.on_new_profile(move || {
        if let Some(w) = w.upgrade() {
            clear_form(&w);
            w.set_edit_name(slint::SharedString::from("新方案"));
            update_status(&w, "正在新建方案，填写后点「保存」", false);
        }
    });

    // 删除方案
    let w = window.as_weak();
    window.on_delete_profile(move || {
        if let Some(w) = w.upgrade() {
            let idx = w.get_selected_index();
            if idx < 0 {
                return;
            }
            let name = STATE.with(|s| {
                let b = s.borrow();
                b.as_ref()
                    .unwrap()
                    .store
                    .profiles
                    .get(idx as usize)
                    .map(|p| p.name.clone())
                    .unwrap_or_default()
            });
            STATE.with(|s| {
                let mut b = s.borrow_mut();
                if let Some(st) = b.as_mut() {
                    if (idx as usize) < st.store.profiles.len() {
                        st.store.profiles.remove(idx as usize);
                    }
                    st.store.last_selected.clear();
                    let _ = st.store.save();
                }
            });
            setup_profiles(&w);
            clear_form(&w);
            update_status_ok(&w, &format!("已删除「{}」", name));
        }
    });

    // 保存方案
    let w = window.as_weak();
    window.on_save_profile(move || {
        if let Some(w) = w.upgrade() {
            let mut p = collect_form(&w);
            if let Err(e) = p.validate() {
                update_status(&w, &e, true);
                return;
            }

            let idx = w.get_selected_index();
            let id = STATE.with(|s| {
                let mut b = s.borrow_mut();
                let st = b.as_mut().unwrap();
                if idx >= 0 && (idx as usize) < st.store.profiles.len() {
                    // 覆盖已有（保留原 id）
                    p.id = st.store.profiles[idx as usize].id.clone();
                    st.store.profiles[idx as usize] = p.clone();
                } else {
                    st.store.profiles.push(p.clone());
                }
                st.store.last_selected = p.id.clone();
                let _ = st.store.save();
                p.id.clone()
            });

            setup_profiles(&w);
            let new_idx = STATE.with(|s| {
                let b = s.borrow();
                b.as_ref()
                    .unwrap()
                    .store
                    .profiles
                    .iter()
                    .position(|x| x.id == id)
                    .map(|i| i as i32)
                    .unwrap_or(-1)
            });
            w.set_selected_index(new_idx);
            update_status_ok(&w, &format!("已保存「{}」", p.name));
        }
    });

    // 一键应用
    let w = window.as_weak();
    window.on_apply_profile(move || {
        if let Some(w) = w.upgrade() {
            let p = collect_form(&w);
            let adapter = w.get_current_adapter().to_string();

            if adapter.is_empty() {
                update_status(&w, "请先在右上角选择要配置的网卡", true);
                return;
            }
            if let Err(e) = p.validate() {
                update_status(&w, &e, true);
                return;
            }

            w.set_busy(true);
            update_status(&w, "正在应用配置…", false);

            match net::apply(&p, &adapter) {
                Ok(msg) => {
                    update_status_ok(&w, &msg);
                }
                Err(e) => {
                    update_status(&w, &e, true);
                }
            }

            // 保存为当前方案（如果是新建的，自动保存）
            let idx = w.get_selected_index();
            let id = STATE.with(|s| {
                let mut b = s.borrow_mut();
                let st = b.as_mut().unwrap();
                let mut p2 = p.clone();
                if idx >= 0 && (idx as usize) < st.store.profiles.len() {
                    p2.id = st.store.profiles[idx as usize].id.clone();
                    st.store.profiles[idx as usize] = p2.clone();
                } else if p2.name.trim() != "新方案" || !p2.ip.is_empty() {
                    st.store.profiles.push(p2.clone());
                }
                st.store.last_selected = p2.id.clone();
                st.store.last_adapter = adapter.clone();
                let _ = st.store.save();
                p2.id
            });

            setup_profiles(&w);
            let new_idx = STATE.with(|s| {
                let b = s.borrow();
                b.as_ref()
                    .unwrap()
                    .store
                    .profiles
                    .iter()
                    .position(|x| x.id == id)
                    .map(|i| i as i32)
                    .unwrap_or(-1)
            });
            w.set_selected_index(new_idx);

            w.set_busy(false);
            refresh_current(&w);
        }
    });

    // 从当前网卡读取
    let w = window.as_weak();
    window.on_capture_current(move || {
        if let Some(w) = w.upgrade() {
            let adapter = w.get_current_adapter().to_string();
            if adapter.is_empty() {
                update_status(&w, "请先选择网卡", true);
                return;
            }
            match net::read_current(&adapter) {
                Some(p) => {
                    w.set_edit_ip(slint::SharedString::from(p.ip.as_str()));
                    w.set_edit_mask(slint::SharedString::from(p.mask.as_str()));
                    w.set_edit_gateway(slint::SharedString::from(p.gateway.as_str()));
                    w.set_edit_dns1(slint::SharedString::from(p.dns1.as_str()));
                    w.set_edit_dns2(slint::SharedString::from(p.dns2.as_str()));
                    // 如实反映网卡当前的 DHCP 状态，不要一律当成静态
                    w.set_edit_dhcp(p.dhcp);

                    if w.get_edit_name().is_empty()
                        || w.get_edit_name() == "新方案"
                        || w.get_edit_name() == "当前配置"
                    {
                        w.set_edit_name(slint::SharedString::from(
                            format!("{} 配置", adapter).as_str(),
                        ));
                    }

                    // 告知用户具体读到了什么，方便判断是否完整
                    let mut parts: Vec<String> = Vec::new();
                    if p.dhcp {
                        parts.push("自动获取(DHCP)".to_string());
                    } else if p.ip.is_empty() {
                        parts.push("未配置 IP".to_string());
                    } else {
                        parts.push(format!("{}/{}", p.ip, crate::store::mask_to_prefix(&p.mask)));
                        if !p.gateway.is_empty() {
                            parts.push(format!("网关 {}", p.gateway));
                        }
                    }
                    if !p.dns1.is_empty() {
                        let mut dns = p.dns1.clone();
                        if !p.dns2.is_empty() {
                            dns.push_str(&format!(", {}", p.dns2));
                        }
                        parts.push(format!("DNS {}", dns));
                    } else {
                        parts.push("无 DNS".to_string());
                    }
                    update_status_ok(&w, &format!("已读取：{}", parts.join("　")));
                }
                None => update_status(&w, "读取当前配置失败", true),
            }
        }
    });
}
