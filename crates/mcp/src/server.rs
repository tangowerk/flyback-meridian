//! An MCP server for one flyback: an AI on this PC sees its screen, presses keys and works with its files and its shell. JSON-RPC over
//! stdio, one message a line; to the device it goes over the system's `ssh`, so only a PC that is paired gets in.

use crate::{link::Flyback, tools};
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::Duration;

pub const USAGE: &str = "usage: {me} [-F FILE] [-i KEY] [-o OPTION]... ADDRESS

An MCP server for the flyback at ADDRESS, over stdin and stdout. The PC has to be paired:
`ssh pair` at the device, then `ssh ADDRESS` here. The options are those of ssh.";
/// So long without a call, and the screen is given back: the TV set stops saying that somebody controls it.
const IDLE: Duration = Duration::from_secs(60);
/// The newest one that this was written for. A client that wants another one gets that, as nothing here differs between them.
const PROTOCOL: &str = "2025-06-18";

/// `me`: how it was called. Returns what the program ends with.
pub fn main(me: &str, args: Vec<String>) -> i32 {
    let stop = || {
        eprintln!("{}", USAGE.replace("{me}", me));
        2
    };
    let mut args = args.into_iter();
    let (mut options, mut address) = (Vec::new(), None);
    while let Some(arg) = args.next() {
        match (&arg[..], args.len()) {
            ("-F" | "-i" | "-o", 1..) => options.extend([arg, args.next().unwrap_or_default()]),
            _ if arg.starts_with('-') || address.is_some() => return stop(),
            _ => address = Some(arg),
        }
    }
    let Some(address) = address else { return stop() };
    let mut flyback = Flyback::new(address, options);
    let (tell, lines) = channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            if line.map(|l| tell.send(l)).is_err() {
                break;
            }
        }
    });
    loop {
        match lines.recv_timeout(IDLE) {
            Ok(line) if line.trim().is_empty() => {}
            Ok(line) => {
                if let Some(answer) = answer(&mut flyback, &line) {
                    let mut out = std::io::stdout().lock();
                    if writeln!(out, "{answer}").and_then(|()| out.flush()).is_err() {
                        return 0;
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => flyback.hang_up(),
            Err(RecvTimeoutError::Disconnected) => return 0,
        }
    }
}

/// Notifications get none.
fn answer(flyback: &mut Flyback, line: &str) -> Option<Value> {
    let error = |id: Value, code: i32, message: &str| Some(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }));
    let Ok(message) = serde_json::from_str::<Value>(line) else { return error(Value::Null, -32700, "not JSON") };
    let id = message.get("id").filter(|id| !id.is_null())?.clone();
    let nothing = json!({});
    let params = message.get("params").unwrap_or(&nothing);
    let result = match message.get("method").and_then(Value::as_str) {
        Some("initialize") => json!({
            "protocolVersion": params.get("protocolVersion").and_then(Value::as_str).unwrap_or(PROTOCOL),
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "flyback", "version": env!("CARGO_PKG_VERSION") },
            "instructions": tools::INSTRUCTIONS,
        }),
        Some("ping") => json!({}),
        Some("tools/list") => json!({ "tools": tools::list() }),
        Some("tools/call") => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            match tools::call(flyback, name, params.get("arguments").unwrap_or(&nothing)) {
                Ok(content) => json!({ "content": content }),
                Err(why) => json!({ "content": [{ "type": "text", "text": why }], "isError": true }),
            }
        }
        // An answer to something that nobody asked.
        None => return None,
        Some(method) => return error(id, -32601, &format!("no method {method:?}")),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(line: &str) -> Option<Value> {
        answer(&mut Flyback::new("nobody.invalid".into(), vec![]), line)
    }

    #[test]
    fn speaks_as_a_client_expects() {
        let hello = ask(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05"}}"#).unwrap();
        assert_eq!((&hello["id"], &hello["result"]["protocolVersion"]), (&json!(1), &json!("2024-11-05")));
        assert_eq!(ask(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#), None);
        assert_eq!(ask(r#"{"jsonrpc":"2.0","id":"a","method":"ping"}"#).unwrap()["result"], json!({}));
        assert_eq!(ask("{").unwrap()["error"]["code"], -32700);
        assert_eq!(ask(r#"{"id":3,"method":"resources/list"}"#).unwrap()["error"]["code"], -32601);
        let bad = ask(r#"{"id":4,"method":"tools/call","params":{"name":"put_file","arguments":{"from":"x","to":"/y"}}}"#).unwrap();
        assert_eq!(bad["result"]["isError"], true);
    }

    #[test]
    fn every_tool_says_what_it_takes() {
        let list = tools::list();
        let names: Vec<_> = list.as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["status", "screenshot", "run", "press", "type", "mouse", "pad", "wait", "open", "insert_disk", "put_file", "get_file"]);
        for tool in list.as_array().unwrap() {
            let schema = &tool["inputSchema"];
            for name in schema["required"].as_array().unwrap() {
                assert!(schema["properties"].get(name.as_str().unwrap()).is_some(), "{tool}");
            }
        }
    }
}
