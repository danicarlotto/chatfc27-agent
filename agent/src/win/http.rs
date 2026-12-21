use super::ffi::{
    HINTERNET, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
    WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_ADDREQ_FLAG_REPLACE, WINHTTP_FLAG_SECURE,
    WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_NEVER,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpAddRequestHeaders,
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetOption, WinHttpSetTimeouts, to_wide,
};
use std::ffi::c_void;
use std::ptr;

#[derive(Debug, Clone)]
pub struct SiteEndpoint {
    pub https: bool,
    pub host: String,
    pub port: u16,
    pub base_path: String,
}

impl SiteEndpoint {
    pub fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim().trim_end_matches('/');
        let (https, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
            (true, r)
        } else if let Some(r) = trimmed.strip_prefix("http://") {
            (false, r)
        } else {
            return Err("URL do site deve iniciar com https://".to_string());
        };
        if rest.contains('@') || rest.contains('?') || rest.contains('#') {
            return Err("URL do site inválida".to_string());
        }
        let (authority, path_part) = match rest.find('/') {
            Some(idx) => (&rest[..idx], &rest[idx..]),
            None => (rest, ""),
        };
        let (host, port) = match authority.rsplit_once(':') {
            Some((h, p)) => (
                h.to_string(),
                p.parse::<u16>().map_err(|_| "Porta inválida na URL".to_string())?,
            ),
            None => (authority.to_string(), if https { 443 } else { 80 }),
        };
        if host.is_empty() {
            return Err("Host vazio na URL".to_string());
        }
        if !https && host != "127.0.0.1" && host != "localhost" {
            return Err("Conexões remotas exigem HTTPS".to_string());
        }
        Ok(Self {
            https,
            host,
            port,
            base_path: path_part.trim_end_matches('/').to_string(),
        })
    }

    pub fn api_path(&self, query: &str) -> String {
        if self.base_path.is_empty() {
            format!("/api.php?{query}")
        } else {
            format!("{}/api.php?{query}", self.base_path)
        }
    }

    pub fn webapp_url(&self) -> String {
        let scheme = if self.https { "https" } else { "http" };
        let default_port = (self.https && self.port == 443) || (!self.https && self.port == 80);
        let authority = if default_port {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        };
        if self.host == "chatfc27.com" || self.host == "www.chatfc27.com" || self.host == "teste.chatfc27.com" {
            format!("{scheme}://{authority}/webapp")
        } else if self.base_path.is_empty() {
            format!("{scheme}://{authority}/")
        } else {
            format!("{scheme}://{authority}{}/", self.base_path)
        }
    }
}

struct HandleGuard(HINTERNET);

impl Drop for HandleGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                WinHttpCloseHandle(self.0);
            }
        }
    }
}

pub struct HttpResponse {
    pub status: u16,
    pub body: String,
}

pub fn request(
    endpoint: &SiteEndpoint,
    method: &str,
    path_and_query: &str,
    body_json: Option<&str>,
    bearer_token: Option<&str>,
    device_header_b64: Option<&str>,
) -> Result<HttpResponse, String> {
    let ua = to_wide(concat!("ChatFC27/", env!("CARGO_PKG_VERSION")));
    let mut session = unsafe {
        WinHttpOpen(
            ua.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            ptr::null(),
            ptr::null(),
            0,
        )
    };
    if session.is_null() {
        session = unsafe {
            WinHttpOpen(
                ua.as_ptr(),
                WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                ptr::null(),
                ptr::null(),
                0,
            )
        };
    }
    if session.is_null() {
        return Err("WinHttpOpen failed".to_string());
    }
    let _session = HandleGuard(session);
    unsafe {
        WinHttpSetTimeouts(session, 5000, 8000, 12000, 15000);
    }

    let host_w = to_wide(&endpoint.host);
    let connect = unsafe { WinHttpConnect(session, host_w.as_ptr(), endpoint.port, 0) };
    if connect.is_null() {
        return Err("WinHttpConnect failed".to_string());
    }
    let _connect = HandleGuard(connect);

    let verb_w = to_wide(method);
    let obj_w = to_wide(path_and_query);
    let flags = if endpoint.https { WINHTTP_FLAG_SECURE } else { 0 };
    let req = unsafe {
        WinHttpOpenRequest(
            connect,
            verb_w.as_ptr(),
            obj_w.as_ptr(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            flags,
        )
    };
    if req.is_null() {
        return Err("WinHttpOpenRequest failed".to_string());
    }
    let _req = HandleGuard(req);

    let no_redirect: u32 = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
    unsafe {
        WinHttpSetOption(
            req,
            WINHTTP_OPTION_REDIRECT_POLICY,
            (&no_redirect as *const u32).cast::<c_void>(),
            std::mem::size_of::<u32>() as u32,
        );
    }

    let mut headers = String::new();
    if body_json.is_some() {
        headers.push_str("Content-Type: application/json; charset=utf-8\r\n");
    }
    if let Some(tok) = bearer_token {
        headers.push_str(&format!("Authorization: Bearer {tok}\r\n"));
    }
    if let Some(dev) = device_header_b64 {
        headers.push_str(&format!("X-ChatFC27-Device: {dev}\r\n"));
    }
    if !headers.is_empty() {
        let headers_w = to_wide(&headers);
        unsafe {
            WinHttpAddRequestHeaders(
                req,
                headers_w.as_ptr(),
                (headers_w.len() - 1) as u32,
                WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
            );
        }
    }

    let payload_bytes = body_json.map(|s| s.as_bytes()).unwrap_or(&[]);
    let sent = unsafe {
        WinHttpSendRequest(
            req,
            ptr::null(),
            0,
            if payload_bytes.is_empty() {
                ptr::null()
            } else {
                payload_bytes.as_ptr().cast::<c_void>()
            },
            payload_bytes.len() as u32,
            payload_bytes.len() as u32,
            0,
        )
    };
    if sent == 0 {
        return Err("Falha ao enviar requisição HTTPS".to_string());
    }
    if unsafe { WinHttpReceiveResponse(req, ptr::null_mut()) } == 0 {
        return Err("Falha ao receber resposta do servidor".to_string());
    }

    let mut status_code: u32 = 0;
    let mut status_len = std::mem::size_of::<u32>() as u32;
    let ok_status = unsafe {
        WinHttpQueryHeaders(
            req,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            ptr::null(),
            (&mut status_code as *mut u32).cast::<c_void>(),
            &mut status_len,
            ptr::null_mut(),
        )
    };
    if ok_status == 0 {
        return Err("Não foi possível ler o código HTTP".to_string());
    }

    let mut out = Vec::new();
    const MAX_BODY: usize = 2 * 1024 * 1024;
    loop {
        let mut avail: u32 = 0;
        if unsafe { WinHttpQueryDataAvailable(req, &mut avail) } == 0 {
            return Err("Falha ao consultar dados da resposta".to_string());
        }
        if avail == 0 {
            break;
        }
        let to_read = (avail as usize).min(MAX_BODY.saturating_sub(out.len()));
        if to_read == 0 {
            break;
        }
        let mut chunk = vec![0u8; to_read];
        let mut read: u32 = 0;
        if unsafe {
            WinHttpReadData(
                req,
                chunk.as_mut_ptr().cast::<c_void>(),
                to_read as u32,
                &mut read,
            )
        } == 0
        {
            return Err("Falha ao ler corpo da resposta".to_string());
        }
        if read == 0 {
            break;
        }
        out.extend_from_slice(&chunk[..read as usize]);
    }

    Ok(HttpResponse {
        status: status_code as u16,
        body: String::from_utf8_lossy(&out).into_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_https_and_rejects_remote_http() {
        let prod = SiteEndpoint::parse("https://chatfc27.com/").unwrap();
        assert!(prod.https);
        assert_eq!(prod.host, "chatfc27.com");
        assert_eq!(prod.port, 443);
        assert_eq!(prod.api_path("action=sync"), "/api.php?action=sync");
        assert_eq!(prod.webapp_url(), "https://chatfc27.com/webapp");

        let local = SiteEndpoint::parse("http://127.0.0.1:8727").unwrap();
        assert!(!local.https);
        assert_eq!(local.port, 8727);
        assert!(SiteEndpoint::parse("http://chatfc27.com").is_err());
    }
}
