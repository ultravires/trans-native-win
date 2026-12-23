//! Minimal HTTPS GET through WinHTTP. WinHTTP is part of Windows, uses the
//! system proxy configuration and keeps the process free of a TLS stack.

use std::ffi::c_void;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, WINHTTP_FLAG_SECURE,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};

use crate::win::wide;

pub struct HttpResponse {
    pub status: u32,
    pub body: String,
}

struct Handle(*mut c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            if !self.0.is_null() {
                WinHttpCloseHandle(self.0);
            }
        }
    }
}

fn last_error(context: &str) -> String {
    let e = std::io::Error::last_os_error();
    match e.raw_os_error() {
        Some(code) => format!("{}（错误码 {}）", context, code),
        None => context.to_string(),
    }
}

pub fn get(url: &str, user_agent: &str, connect_ms: i32, receive_ms: i32) -> Result<HttpResponse, String> {
    let Some(rest) = url.strip_prefix("https://") else {
        return Err("仅支持 HTTPS 地址".to_string());
    };
    let (host, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    if host.is_empty() {
        return Err("无效的请求地址".to_string());
    }

    let agent = wide(user_agent);
    let host_w = wide(host);
    let path_w = wide(path);
    let verb = wide("GET");
    let headers = wide(
        "Accept: */*\r\nAccept-Language: zh-CN,zh;q=0.9,en;q=0.8\r\nCache-Control: no-cache\r\n",
    );

    unsafe {
        let mut session = WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        );
        if session.is_null() {
            session = WinHttpOpen(
                agent.as_ptr(),
                WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                null(),
                null(),
                0,
            );
        }
        if session.is_null() {
            return Err(last_error("无法初始化网络会话"));
        }
        let session = Handle(session);
        WinHttpSetTimeouts(session.0, 3000, connect_ms, 4000, receive_ms);

        let connect = WinHttpConnect(session.0, host_w.as_ptr(), 443, 0);
        if connect.is_null() {
            return Err(last_error("无法连接翻译服务"));
        }
        let connect = Handle(connect);

        let request = WinHttpOpenRequest(
            connect.0,
            verb.as_ptr(),
            path_w.as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        );
        if request.is_null() {
            return Err(last_error("无法创建网络请求"));
        }
        let request = Handle(request);

        if WinHttpSendRequest(
            request.0,
            headers.as_ptr(),
            u32::MAX,
            null(),
            0,
            0,
            0,
        ) == 0
        {
            return Err(last_error("发送请求失败"));
        }
        if WinHttpReceiveResponse(request.0, null_mut()) == 0 {
            return Err(last_error("等待服务器响应失败"));
        }

        let mut status: u32 = 0;
        let mut status_len: u32 = std::mem::size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            &mut status as *mut u32 as *mut c_void,
            &mut status_len,
            null_mut(),
        );

        let mut body = Vec::with_capacity(4096);
        let mut buffer = [0u8; 16 * 1024];
        loop {
            let mut read: u32 = 0;
            if WinHttpReadData(
                request.0,
                buffer.as_mut_ptr() as *mut c_void,
                buffer.len() as u32,
                &mut read,
            ) == 0
            {
                return Err(last_error("读取响应失败"));
            }
            if read == 0 {
                break;
            }
            if body.len() + read as usize > 4 * 1024 * 1024 {
                return Err("响应内容过大".to_string());
            }
            body.extend_from_slice(&buffer[..read as usize]);
        }

        Ok(HttpResponse {
            status,
            body: String::from_utf8_lossy(&body).into_owned(),
        })
    }
}
