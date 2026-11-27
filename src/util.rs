//! 通用工具：宽字符转换、隐藏执行外部命令

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::Storage::FileSystem::ReadFile;
use windows_sys::Win32::Foundation::WAIT_TIMEOUT;
use windows_sys::Win32::System::Threading::{
    CreateProcessW, GetExitCodeProcess, TerminateProcess, WaitForSingleObject, CREATE_NO_WINDOW,
    PROCESS_INFORMATION, STARTUPINFOW,
};

/// run_hidden 的专用返回码：表示命令超时未完成（区别于普通错误码）
pub const TIMEOUT_CODE: i32 = -1001;

/// 以 0 结尾的 ANSI 指针 -> String
pub fn from_ansi_ptr(p: *const i8) -> String {
    if p.is_null() {
        return String::new();
    }
    unsafe {
        let mut len = 0usize;
        while *p.add(len) != 0 {
            len += 1;
            if len > 512 {
                break;
            }
        }
        let slice = std::slice::from_raw_parts(p as *const u8, len);
        String::from_utf8_lossy(slice).into_owned()
    }
}

/// ANSI 定长字符数组 -> String
pub fn from_ansi_buf(buf: &[i8]) -> String {
    let bytes: Vec<u8> = buf
        .iter()
        .take_while(|&&c| c != 0)
        .map(|&c| c as u8)
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// 以 0 结尾的 UTF-16 指针 -> String
pub fn from_wide_ptr(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    unsafe {
        let mut len = 0usize;
        while *p.add(len) != 0 {
            len += 1;
            if len > 512 {
                break;
            }
        }
        let slice = std::slice::from_raw_parts(p, len);
        OsString::from_wide(slice).to_string_lossy().into_owned()
    }
}

/// 执行外部命令（无窗口），返回 (退出码, 合并输出)。默认超时 60 秒。
pub fn run_hidden(cmdline: &str) -> (i32, String) {
    run_hidden_timeout(cmdline, 60_000)
}

/// 执行外部命令（无窗口），可指定超时（毫秒）。
pub fn run_hidden_timeout(cmdline: &str, timeout_ms: u32) -> (i32, String) {
    unsafe {
        let mut si: STARTUPINFOW = std::mem::zeroed();
        si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;

        // 创建匿名管道接收子进程输出
        let mut read_pipe: HANDLE = std::ptr::null_mut();
        let mut write_pipe: HANDLE = std::ptr::null_mut();
        let mut sa = windows_sys::Win32::Security::SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<windows_sys::Win32::Security::SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: std::ptr::null_mut(),
            bInheritHandle: 1,
        };
        let ok = windows_sys::Win32::System::Pipes::CreatePipe(
            &mut read_pipe,
            &mut write_pipe,
            &mut sa,
            0,
        );
        if ok == 0 {
            return (-1, "创建管道失败".to_string());
        }

        si.dwFlags = 0x00000100; // STARTF_USESTDHANDLES
        si.hStdOutput = write_pipe;
        si.hStdError = write_pipe;
        si.hStdInput = std::ptr::null_mut();
        si.wShowWindow = 0; // SW_HIDE

        let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
        let mut cmd: Vec<u16> = cmdline.encode_utf16().chain(std::iter::once(0)).collect();

        let created = CreateProcessW(
            std::ptr::null(),
            cmd.as_mut_ptr(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            1,
            CREATE_NO_WINDOW,
            std::ptr::null(),
            std::ptr::null(),
            &si,
            &mut pi,
        );

        CloseHandle(write_pipe);

        if created == 0 {
            CloseHandle(read_pipe);
            let err = windows_sys::Win32::Foundation::GetLastError();
            return (-1, format!("无法启动进程（错误码 {}）", err));
        }

        // 读取全部输出
        let mut out = Vec::<u8>::new();
        let mut buf = [0u8; 4096];
        loop {
            let mut read: u32 = 0;
            let ok = ReadFile(
                read_pipe,
                buf.as_mut_ptr() as *mut _,
                buf.len() as u32,
                &mut read,
                std::ptr::null_mut(),
            );
            if ok == 0 || read == 0 {
                break;
            }
            out.extend_from_slice(&buf[..read as usize]);
        }
        CloseHandle(read_pipe);

        // 等待子进程结束。超时时间按用途区分：
        // 大多数 netsh 命令几百毫秒内完成，但 ipconfig /renew 在多网卡环境下
        // 可能等待全部网卡应答，耗时很长。超时后不应把它当成"失败"——
        // 取到的退出码会是 STILL_ACTIVE(259)，语义上是"还在跑"，不是错误。
        let wait = WaitForSingleObject(pi.hProcess, timeout_ms);
        let mut code: u32 = 0;

        if wait == WAIT_TIMEOUT {
            // 超时：进程仍在运行，直接判定为"未完成"
            TerminateProcess(pi.hProcess, 1);
            WaitForSingleObject(pi.hProcess, 2000);
            GetExitCodeProcess(pi.hProcess, &mut code);
            CloseHandle(pi.hProcess);
            CloseHandle(pi.hThread);
            let text = decode_oem(&out);
            return (TIMEOUT_CODE, text);
        }

        GetExitCodeProcess(pi.hProcess, &mut code);
        CloseHandle(pi.hProcess);
        CloseHandle(pi.hThread);

        let text = decode_oem(&out);
        (code as i32, text)
    }
}

/// 按系统 ANSI 代码页解码
fn decode_oem(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    unsafe {
        let cp = windows_sys::Win32::Globalization::GetACP();
        let need = windows_sys::Win32::Globalization::MultiByteToWideChar(
            cp,
            0,
            bytes.as_ptr(),
            bytes.len() as i32,
            std::ptr::null_mut(),
            0,
        );
        if need <= 0 {
            return String::from_utf8_lossy(bytes).into_owned();
        }
        let mut buf = vec![0u16; need as usize];
        windows_sys::Win32::Globalization::MultiByteToWideChar(
            cp,
            0,
            bytes.as_ptr(),
            bytes.len() as i32,
            buf.as_mut_ptr(),
            need,
        );
        String::from_utf16_lossy(&buf)
    }
}