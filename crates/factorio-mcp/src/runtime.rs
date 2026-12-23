//! Run self-contained Lua snippets inside Factorio over RCON and parse JSON replies.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use regex::Regex;
use serde_json::{Map, Number, Value, json};
use uuid::Uuid;

use crate::error::{Error, Result};
use crate::lua_embed::{load_snippet, snippet_hash};
use crate::rcon::{MAX_PACKET, RconClient};

/// Multiplayer-desync-safe cached snippet dispatcher stored as plain source string in `storage.__fmcp.r`.
///
/// Why this is 100% desync-safe:
/// - `storage.__fmcp` stores ONLY plain strings/tables (serialized in saves & map downloads to joining peers).
/// - Each peer lazily compiles `_G.__fmcp_r`, `_G.__fmcp_mcp`, and `_G.__fmcp_fn[name]` deterministically
///   from the identical synced `storage.__fmcp` strings on the exact same tick.
/// - Cuts steady-state RCON command size from 18–57 KB down to ~180 bytes (1 game tick = 16.7 ms instead of
///   750–2,000 ms under Factorio's default 100 B/tick multiplayer segmenter).
const FMCP_RUNNER_SRC: &str = r#"return function(name, ph, sh, raw_args)
local c = storage.__fmcp
local p_src = c and ((c.ps and c.ps[ph]) or (c.ph == ph and c.p))
if not p_src then return '{"__fmcp_miss":"p"}' end
local s_src = c and ((c.sv and c.sv[name] and c.sv[name][sh]) or (c.s and c.s[name] and c.s[name].h == sh and c.s[name].b))
if not s_src then return '{"__fmcp_miss":"s"}' end
_G.__fmcp_mcps = _G.__fmcp_mcps or {}
local mcp = _G.__fmcp_mcps[ph]
if not mcp then
  local pf, perr = load(p_src .. "\nreturn MCP", "fmcp:prelude")
  if not pf then return helpers.table_to_json({ ok = false, error = "prelude compile: " .. tostring(perr) }) end
  mcp = pf()
  _G.__fmcp_mcps[ph] = mcp
end
_G.__fmcp_fns = _G.__fmcp_fns or {}
local fk = ph .. ":" .. name .. ":" .. sh
local fn = _G.__fmcp_fns[fk]
if not fn then
  local sf, serr = load("local MCP = ...\nreturn function(args)\n" .. s_src .. "\nend", "fmcp:" .. name)
  if not sf then return helpers.table_to_json({ ok = false, error = "snippet compile (" .. name .. "): " .. tostring(serr) }) end
  fn = sf(mcp)
  _G.__fmcp_fns[fk] = fn
end
local a = helpers.json_to_table(raw_args) or {}
local ok, r = pcall(fn, a)
if ok then
  local ok2, j = pcall(function() return helpers.table_to_json({ ok = true, result = mcp.S(r, 64) }) end)
  if ok2 then return j end
  r = "result serialization failed: " .. tostring(j)
end
if type(r) == "table" and r.mcp_error then r = r.mcp_error end
return helpers.table_to_json({ ok = false, error = tostring(r) })
end"#;

/// Factorio accepts multi-megabyte RCON packets; text larger than INLINE_LIMIT is uploaded in chunks.
pub const UPLOAD_CHUNK: usize = 1_000_000;
pub const INLINE_LIMIT: usize = 4_000_000;

/// Quote arbitrary text as a Lua long string `[==[...]==]`.
///
/// Checks both embedded closing delimiters and trailing `]` / `]=...` that would
/// otherwise merge with the closing delimiter and produce invalid Lua.
pub fn lua_long_string(text: &str) -> String {
    let mut level = 0usize;
    loop {
        let eq = "=".repeat(level);
        let closer = format!("]{eq}]");
        let tail = &closer[..closer.len() - 1];
        if !text.contains(&closer) && !text.ends_with(tail) {
            // A leading newline inside a Lua long string is dropped by Lua -> pad it.
            return format!("[{eq}[\n{text}]{eq}]");
        }
        level += 1;
    }
}

/// Split UTF-8 text into chunks each encoding to at most `max_bytes` UTF-8 bytes.
pub fn iter_utf8_chunks(text: &str, max_bytes: usize) -> Vec<&str> {
    if text.len() <= max_bytes {
        return vec![text];
    }
    let mut chunks = Vec::new();
    let mut pos = 0;
    let bytes = text.as_bytes();
    while pos < bytes.len() {
        let mut end = (pos + max_bytes).min(bytes.len());
        while end > pos && !text.is_char_boundary(end) {
            end -= 1;
        }
        if end == pos {
            end = (pos + 1).min(bytes.len());
            while end < bytes.len() && !text.is_char_boundary(end) {
                end += 1;
            }
        }
        chunks.push(&text[pos..end]);
        pos = end;
    }
    chunks
}

fn clean_float_value(f: f64) -> Number {
    if !f.is_finite() {
        return Number::from(0);
    }
    // Format to 15 significant digits (matches Python `float(f"{x:.15g}")`) to strip
    // IEEE-754 representation tails printed by Factorio's 17-digit double serializer.
    let s = format!("{f:.14e}");
    let cleaned = s.parse::<f64>().unwrap_or(f);
    // If the cleaned float is an exact integer within safe range, keep float or int cleanly.
    Number::from_f64(cleaned).unwrap_or_else(|| Number::from(0))
}

/// Recursively restore `"__MCP_EMPTY_ARRAY__"` sentinels and clean Factorio's 17-digit floats.
pub fn normalize_factorio_json(val: Value) -> Value {
    match val {
        Value::String(ref s) if s == "__MCP_EMPTY_ARRAY__" => Value::Array(Vec::new()),
        Value::Number(n) => {
            if n.is_i64() || n.is_u64() {
                Value::Number(n)
            } else if let Some(f) = n.as_f64() {
                Value::Number(clean_float_value(f))
            } else {
                Value::Number(n)
            }
        }
        Value::Array(arr) => Value::Array(arr.into_iter().map(normalize_factorio_json).collect()),
        Value::Object(map) => {
            let mut out = Map::with_capacity(map.len());
            for (k, v) in map {
                out.insert(k, normalize_factorio_json(v));
            }
            Value::Object(out)
        }
        other => other,
    }
}

fn fix_lines(msg: &str, offset: usize) -> String {
    static LINE_RE: OnceLock<Regex> = OnceLock::new();
    let re = LINE_RE.get_or_init(|| {
        Regex::new(r#"\[string "local MCP = \{\}\.\.\."\]:(\d+):"#).expect("valid regex")
    });
    re.replace_all(msg, |caps: &regex::Captures| {
        let raw_line: usize = caps[1].parse().unwrap_or(0);
        if raw_line > offset {
            format!("[lua line {}]:", raw_line - offset)
        } else {
            format!("[prelude line {raw_line}]:")
        }
    })
    .into_owned()
}

fn validate_mod_name(m: &str) -> Result<()> {
    static MOD_RE: OnceLock<Regex> = OnceLock::new();
    let re = MOD_RE.get_or_init(|| Regex::new(r"^[A-Za-z0-9_\-]+$").expect("valid regex"));
    if !re.is_match(m) {
        return Err(Error::Factorio(format!("invalid mod name '{m}'")));
    }
    Ok(())
}

pub struct Factorio {
    rcon: Arc<RconClient>,
    read_only: bool,
    /// `connect_count` for which we already observed a non-empty Lua reply (0 = none yet).
    unlocked_conn: AtomicU64,
}

impl Clone for Factorio {
    fn clone(&self) -> Self {
        Self {
            rcon: self.rcon.clone(),
            read_only: self.read_only,
            unlocked_conn: AtomicU64::new(self.unlocked_conn.load(Ordering::Relaxed)),
        }
    }
}

impl Factorio {
    pub fn new(rcon: Arc<RconClient>, read_only: bool) -> Self {
        Self {
            rcon,
            read_only,
            unlocked_conn: AtomicU64::new(0),
        }
    }

    pub fn rcon(&self) -> &Arc<RconClient> {
        &self.rcon
    }

    pub fn read_only(&self) -> bool {
        self.read_only
    }

    fn sc_prefix(mod_name: Option<&str>) -> Result<String> {
        let mut prefix = String::from("/sc ");
        if let Some(m) = mod_name
            && !m.is_empty()
            && m != "level"
        {
            validate_mod_name(m)?;
            prefix.push_str("__");
            prefix.push_str(m);
            prefix.push_str("__ ");
        }
        Ok(prefix)
    }

    pub fn build_command(
        &self,
        body: &str,
        args: &Value,
        mod_name: Option<&str>,
    ) -> Result<String> {
        let prefix = Self::sc_prefix(mod_name)?;
        let prelude = load_snippet("_prelude")?;
        let args_json = if args.is_null() {
            "{}".to_owned()
        } else {
            serde_json::to_string(args)?
        };
        let mut cmd = String::with_capacity(prelude.len() + body.len() + args_json.len() + 320);
        cmd.push_str(&prefix);
        cmd.push_str(prelude);
        cmd.push_str("\nlocal __args = helpers.json_to_table(");
        cmd.push_str(&lua_long_string(&args_json));
        cmd.push_str(") or {}\nlocal function __main(args)\n");
        cmd.push_str(body);
        cmd.push_str("\nend\nlocal __ok, __r = pcall(__main, __args)\nlocal __e\n");
        cmd.push_str(
            "if __ok then __ok, __e = pcall(function() return helpers.table_to_json({ok=true, result=MCP.S(__r, 64)}) end) ",
        );
        cmd.push_str(
            "if __ok then rcon.print(__e) return end __r = 'result serialization failed: ' .. tostring(__e) end\n",
        );
        cmd.push_str("if type(__r) == 'table' and __r.mcp_error then __r = __r.mcp_error end\n");
        cmd.push_str("rcon.print(helpers.table_to_json({ok=false, error=tostring(__r)}))");
        Ok(cmd)
    }

    pub fn parse_response(raw: &str) -> Result<Value> {
        Self::parse_response_for_mod(raw, None)
    }

    pub fn parse_response_for_mod(raw: &str, mod_name: Option<&str>) -> Result<Value> {
        let text = raw.trim();
        if text.is_empty() {
            return Err(Error::Factorio(
                "empty response from Factorio (check that RCON commands are enabled: in dedicated server \
                 server-settings.json set \"allow_commands\": \"true\" as a quoted string, not boolean true)"
                    .into(),
            ));
        }
        let mut parsed: Option<Value> = None;
        for line in text.lines().rev() {
            let line = line.trim();
            if line.starts_with(r#"{"ok":"#)
                || line.starts_with(r#"{"error":"#)
                || line.starts_with(r#"{"result":"#)
            {
                if let Ok(v) = serde_json::from_str::<Value>(line) {
                    parsed = Some(v);
                    break;
                }
            }
        }
        let Some(Value::Object(mut map)) = parsed else {
            let lower = text.to_ascii_lowercase();
            if let Some(m) = mod_name {
                if lower.contains("unknown mod")
                    || lower.contains("doesn't exist")
                    || lower.contains("does not exist")
                    || lower.contains("no mod")
                    || lower.contains("cannot execute")
                    || lower.contains(&format!("__{m}__"))
                {
                    return Err(Error::Factorio(format!(
                        "Mod '{m}' is not active in this save (cannot run /sc __{m}__)"
                    )));
                }
            }
            let first_line = text.lines().next().unwrap_or(text);
            let preview: String = first_line.chars().take(320).collect();
            return Err(Error::Factorio(format!(
                "unexpected response from Factorio: {preview}"
            )));
        };
        let Some(ok_val) = map.get("ok").and_then(Value::as_bool) else {
            let first_line = text.lines().next().unwrap_or(text);
            let preview: String = first_line.chars().take(320).collect();
            return Err(Error::Factorio(format!(
                "unexpected response from Factorio: {preview}"
            )));
        };
        if !ok_val {
            let err_str = match map.remove("error") {
                Some(Value::String(s)) => s,
                Some(other) => other.to_string(),
                None => "unknown error".into(),
            };
            return Err(Error::Factorio(err_str));
        }
        let result = map.remove("result").unwrap_or(Value::Null);
        Ok(normalize_factorio_json(result))
    }

    async fn exec_with_unlock(
        &self,
        cmd: &str,
        cmd_timeout: Option<Duration>,
    ) -> Result<String> {
        let mut raw = self.rcon.execute(cmd, cmd_timeout).await?;
        let conn = self.rcon.connect_count();
        if raw.trim().is_empty() && self.unlocked_conn.load(Ordering::Acquire) != conn {
            // Very first /sc command on a save is swallowed by Factorio's achievement warning.
            // Repeat once per RCON connection.
            raw = self.rcon.execute(cmd, cmd_timeout).await?;
        }
        Ok(raw)
    }

    fn parse_cache_miss(raw: &str) -> Option<&'static str> {
        for line in raw.trim().lines().rev() {
            let l = line.trim();
            if l == r#"{"__fmcp_miss":"r"}"# {
                return Some("r");
            }
            if l == r#"{"__fmcp_miss":"p"}"# {
                return Some("p");
            }
            if l == r#"{"__fmcp_miss":"s"}"# {
                return Some("s");
            }
        }
        None
    }

    fn build_cached_call(
        prefix: &str,
        name: &str,
        p_hash: &str,
        s_hash: &str,
        args_json: &str,
    ) -> String {
        let q_args = lua_long_string(args_json);
        format!(
            "{prefix}local r=_G.__fmcp_r;if not r then local c=storage.__fmcp;if c and c.r then r=load(c.r,'fmcp:r')();_G.__fmcp_r=r end end;rcon.print(r and r('{name}','{p_hash}','{s_hash}',{q_args})or'{{\"__fmcp_miss\":\"r\"}}')"
        )
    }

    fn build_prelude_upload_cmd(prefix: &str, p_hash: &str, prelude: &str) -> String {
        let q_runner = lua_long_string(FMCP_RUNNER_SRC);
        let q_prelude = lua_long_string(prelude);
        format!(
            "{prefix}storage.__fmcp=storage.__fmcp or {{}};local c=storage.__fmcp;c.r={q_runner};c.ph='{p_hash}';c.p={q_prelude};c.ps=c.ps or {{}};c.po=c.po or {{}};if not c.ps['{p_hash}'] then c.po[#c.po+1]='{p_hash}';while #c.po>3 do local old=table.remove(c.po,1);if old~='{p_hash}' then c.ps[old]=nil end end end;c.ps['{p_hash}']=c.p;c.s=c.s or {{}};c.sv=c.sv or {{}};c.so=c.so or {{}};_G.__fmcp_r=nil;_G.__fmcp_ph=nil;_G.__fmcp_mcp=nil;_G.__fmcp_fn=nil;_G.__fmcp_fh=nil;_G.__fmcp_mcps=nil;_G.__fmcp_fns=nil;rcon.print('{{\"ok\":true,\"result\":true}}')"
        )
    }

    fn build_snippet_upload_cmd(prefix: &str, name: &str, s_hash: &str, body: &str) -> String {
        let q_body = lua_long_string(body);
        format!(
            "{prefix}storage.__fmcp=storage.__fmcp or {{}};local c=storage.__fmcp;c.s=c.s or {{}};c.s['{name}']={{h='{s_hash}',b={q_body}}};c.sv=c.sv or {{}};c.sv['{name}']=c.sv['{name}'] or {{}};c.so=c.so or {{}};c.so['{name}']=c.so['{name}'] or {{}};local sv,so=c.sv['{name}'],c.so['{name}'];if not sv['{s_hash}'] then so[#so+1]='{s_hash}';while #so>2 do local old=table.remove(so,1);if old~='{s_hash}' then sv[old]=nil end end end;sv['{s_hash}']=c.s['{name}'].b;if _G.__fmcp_fn then _G.__fmcp_fn['{name}']=nil;_G.__fmcp_fh['{name}']=nil end;_G.__fmcp_fns=nil;rcon.print('{{\"ok\":true,\"result\":true}}')"
        )
    }

    async fn upload_prelude_cache(
        &self,
        prefix: &str,
        p_hash: &str,
        prelude: &str,
        cmd_timeout: Option<Duration>,
    ) -> Result<()> {
        let cmd = Self::build_prelude_upload_cmd(prefix, p_hash, prelude);
        let raw = self.exec_with_unlock(&cmd, cmd_timeout).await?;
        let _ = Self::parse_response_for_mod(&raw, None)?;
        Ok(())
    }

    async fn upload_snippet_cache(
        &self,
        prefix: &str,
        name: &str,
        s_hash: &str,
        body: &str,
        cmd_timeout: Option<Duration>,
    ) -> Result<()> {
        let cmd = Self::build_snippet_upload_cmd(prefix, name, s_hash, body);
        let raw = self.exec_with_unlock(&cmd, cmd_timeout).await?;
        let _ = Self::parse_response_for_mod(&raw, None)?;
        Ok(())
    }

    pub async fn run(
        &self,
        body: &str,
        args: Value,
        mod_name: Option<&str>,
        cmd_timeout: Option<Duration>,
    ) -> Result<Value> {
        let cmd = self.build_command(body, &args, mod_name)?;
        let marker = "local function __main(args)\n";
        let offset = cmd
            .find(marker)
            .map(|idx| cmd[..idx].bytes().filter(|&b| b == b'\n').count() + 1)
            .unwrap_or(0);
        if cmd.len() > MAX_PACKET - 64 {
            return Err(Error::Rcon(format!(
                "Lua command too large ({} bytes)",
                cmd.len()
            )));
        }

        let raw = self.exec_with_unlock(&cmd, cmd_timeout).await?;
        match Self::parse_response_for_mod(&raw, mod_name) {
            Ok(v) => {
                self.unlocked_conn.store(self.rcon.connect_count(), Ordering::Release);
                Ok(v)
            }
            Err(Error::Factorio(msg)) => Err(Error::Factorio(fix_lines(&msg, offset))),
            Err(e) => Err(e),
        }
    }

    pub async fn snippet(
        &self,
        name: &str,
        args: Value,
        mod_name: Option<&str>,
        cmd_timeout: Option<Duration>,
    ) -> Result<Value> {
        let body = load_snippet(name)?;
        let prelude = load_snippet("_prelude")?;
        let p_hash = snippet_hash("_prelude")?;
        let s_hash = snippet_hash(name)?;
        let prefix = Self::sc_prefix(mod_name)?;
        let args_json = if args.is_null() {
            "{}".to_owned()
        } else {
            serde_json::to_string(&args)?
        };

        let fast_cmd = Self::build_cached_call(&prefix, name, p_hash, s_hash, &args_json);
        if fast_cmd.len() > MAX_PACKET - 64 {
            return self.run(body, args, mod_name, cmd_timeout).await;
        }

        // Fast path: ~180 bytes (1 tick = 16.7ms on multiplayer servers!)
        let mut raw = self.exec_with_unlock(&fast_cmd, cmd_timeout).await?;
        for _ in 0..2 {
            let Some(miss) = Self::parse_cache_miss(&raw) else {
                break;
            };
            self.unlocked_conn.store(self.rcon.connect_count(), Ordering::Release);
            match miss {
                "r" | "p" => {
                    if self.upload_prelude_cache(&prefix, p_hash, prelude, cmd_timeout).await.is_err()
                        || self.upload_snippet_cache(&prefix, name, s_hash, body, cmd_timeout).await.is_err()
                    {
                        return self.run(body, args, mod_name, cmd_timeout).await;
                    }
                }
                "s" => {
                    if self.upload_snippet_cache(&prefix, name, s_hash, body, cmd_timeout).await.is_err() {
                        return self.run(body, args, mod_name, cmd_timeout).await;
                    }
                }
                _ => break,
            }
            raw = self.exec_with_unlock(&fast_cmd, cmd_timeout).await?;
        }

        // Fail-safe against concurrent multi-version rolling upgrades (e.g. an older client
        // overwriting storage.__fmcp.r/ph mid-call): fall back to self-contained inline execution
        // so raw `{"__fmcp_miss":...}` sentinels can never leak as tool errors.
        if Self::parse_cache_miss(&raw).is_some() {
            return self.run(body, args, mod_name, cmd_timeout).await;
        }

        match Self::parse_response_for_mod(&raw, mod_name) {
            Ok(v) => {
                self.unlocked_conn.store(self.rcon.connect_count(), Ordering::Release);
                Ok(v)
            }
            Err(e) => Err(e),
        }
    }

    pub async fn upload(&self, text: &str, mod_name: Option<&str>) -> Result<String> {
        let key = Uuid::new_v4().simple().to_string()[..12].to_owned();
        let chunks = iter_utf8_chunks(text, UPLOAD_CHUNK);
        let body = "storage.__factorio_mcp_upload = storage.__factorio_mcp_upload or {}\n\
            local t = storage.__factorio_mcp_upload[args.k] or {}\n\
            storage.__factorio_mcp_upload[args.k] = t\n\
            t[args.n] = args.c\n\
            return #t";
        for (i, chunk) in chunks.into_iter().enumerate() {
            let res = self
                .run(body, json!({ "k": key, "n": i + 1, "c": chunk }), mod_name, None)
                .await;
            if let Err(e) = res {
                self.cleanup_upload(&key, mod_name).await;
                return Err(e);
            }
        }
        Ok(key)
    }

    pub async fn cleanup_upload(&self, key: &str, mod_name: Option<&str>) {
        let body = "local st = storage.__factorio_mcp_upload\n\
            if st then st[args.k] = nil if next(st) == nil then storage.__factorio_mcp_upload = nil end end\n\
            return true";
        let _ = self
            .run(body, json!({ "k": key }), mod_name, Some(Duration::from_secs(5)))
            .await;
    }

    /// Run an operation that needs a potentially huge text argument (inline or chunk-uploaded),
    /// automatically cleaning up any uploaded chunks if `f` returns an error.
    pub async fn with_text_arg<F, Fut>(
        &self,
        text: &str,
        mod_name: Option<&str>,
        f: F,
    ) -> Result<Value>
    where
        F: FnOnce(Map<String, Value>) -> Fut,
        Fut: std::future::Future<Output = Result<Value>>,
    {
        let mut frag = Map::new();
        let upload_key = if text.len() <= INLINE_LIMIT {
            frag.insert("text".into(), Value::String(text.to_owned()));
            None
        } else {
            let key = self.upload(text, mod_name).await?;
            frag.insert("upload_key".into(), Value::String(key.clone()));
            Some(key)
        };
        let res = f(frag).await;
        if res.is_err()
            && let Some(ref key) = upload_key
        {
            self.cleanup_upload(key, mod_name).await;
        }
        res
    }

    pub async fn raw_command(&self, command: &str) -> Result<String> {
        self.rcon.execute(command, None).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lua_long_string_handles_brackets_and_trailing() {
        for s in ["", "hello", "a]b", "a]]b", "ends]", "ends]=", "ends]==]x]="] {
            let q = lua_long_string(s);
            assert!(q.starts_with('[') && q.ends_with(']'));
            // Find opening delimiter `[=*[\n`
            let open_end = q.find("[\n").unwrap();
            let eq_count = open_end - 1;
            let eq = "=".repeat(eq_count);
            let expected_open = format!("[{eq}[\n");
            let expected_close = format!("]{eq}]");
            assert!(q.starts_with(&expected_open));
            assert!(q.ends_with(&expected_close));
            let inner = &q[expected_open.len()..q.len() - expected_close.len()];
            assert_eq!(inner, s);
            assert!(!inner.contains(&expected_close));
            assert!(!inner.ends_with(&expected_close[..expected_close.len() - 1]));
        }
    }

    #[test]
    fn utf8_chunk_splitting_preserves_multibyte() {
        let s = "工厂蓝图🚀测试".repeat(50);
        let chunks = iter_utf8_chunks(&s, 17);
        assert!(chunks.iter().all(|c| c.len() <= 17));
        let joined: String = chunks.into_iter().collect();
        assert_eq!(joined, s);
    }

    #[test]
    fn parse_envelope_restores_empty_array_and_cleans_floats() {
        let raw = "Warning: something\n{\"ok\":true,\"result\":{\"arr\":\"__MCP_EMPTY_ARRAY__\",\"v\":0.23400000000000004,\"big\":1234567890123456}}";
        let v = Factorio::parse_response(raw).unwrap();
        assert_eq!(v["arr"], json!([]));
        assert_eq!(v["v"].as_f64().unwrap(), 0.234);
        assert_eq!(v["big"].as_i64().unwrap(), 1234567890123456);
    }

    #[test]
    fn fix_lines_maps_chunk_offset() {
        let msg = r#"[string "local MCP = {}..."]:125: attempt to index nil"#;
        assert_eq!(fix_lines(msg, 120), "[lua line 5]: attempt to index nil");
        assert_eq!(fix_lines(msg, 130), "[prelude line 125]: attempt to index nil");
    }

    #[test]
    fn unknown_mod_and_empty_responses_return_clean_hints() {
        let err = Factorio::parse_response_for_mod(
            "Cannot execute command. Error: Unknown mod: helmod\nlocal MCP = {} ... 2000 bytes",
            Some("helmod"),
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("Mod 'helmod' is not active"), "got: {err}");
        assert!(!err.contains("local MCP"), "leaked raw lua: {err}");

        let empty_err = Factorio::parse_response("").unwrap_err().to_string();
        assert!(empty_err.contains("allow_commands"), "got: {empty_err}");
    }

    #[test]
    fn cache_miss_detection_and_multiversion_upload_cmds() {
        assert_eq!(Factorio::parse_cache_miss(r#"{"__fmcp_miss":"r"}"#), Some("r"));
        assert_eq!(Factorio::parse_cache_miss("warn\n{\"__fmcp_miss\":\"p\"}"), Some("p"));
        assert_eq!(Factorio::parse_cache_miss(r#"{"__fmcp_miss":"s"}"#), Some("s"));
        assert_eq!(Factorio::parse_cache_miss(r#"{"ok":true,"result":{}}"#), None);

        let pcmd = Factorio::build_prelude_upload_cmd("/sc ", "ph1", "local MCP={}");
        assert!(pcmd.contains("c.ps['ph1']=c.p"));
        assert!(pcmd.contains("c.po[#c.po+1]='ph1'"));
        assert!(FMCP_RUNNER_SRC.contains("c.ps and c.ps[ph]"));
        assert!(FMCP_RUNNER_SRC.contains("c.sv and c.sv[name] and c.sv[name][sh]"));

        let scmd = Factorio::build_snippet_upload_cmd("/sc ", "ai_walk_to", "sh1", "return 1");
        assert!(scmd.contains("sv['sh1']=c.s['ai_walk_to'].b"));
    }
}
