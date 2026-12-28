// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The prompts: a task's opening message for an agent, with its method. MCP serves them
//! (`prompts/list`, `prompts/get`: a client shows them as commands), and the help shows them
//! filled with their defaults, to copy into any agent. The rules (the person's cards, reading
//! commands, the person's approval) are the server's instructions and the tools' descriptions, not
//! these texts: they say what to do and how.

use serde_json::{json, Map, Value};

/// An argument of a prompt: a few words that take the place of `{name}` in its text.
pub struct Arg {
    pub name: &'static str,
    pub description: &'static str,
    /// The words in its place when the agent's person gives none.
    pub default: &'static str,
}

pub struct Prompt {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub args: &'static [Arg],
    /// The message, `{name}` standing for each argument.
    pub text: &'static str,
}

pub const PROMPTS: &[Prompt] = &[
    Prompt {
        name: "explore_card",
        title: "Explore a card",
        description: "Find what a card holds with reading commands, and report it in a table.",
        args: &[Arg {
            name: "reader",
            description: "The reader, by name or number. Default: the first that holds a \
                card.",
            default: "the first reader that holds a card",
        }],
        text: "\
With ApduStudio's tools, explore the card in {reader}, with reading commands only.

1. List the readers, connect, and say what the ATR tells: the protocol, the historical bytes.
2. Find the card's applications: select the master file (3F00) and EF.DIR (2F00), read its \
records, and select each application it lists by its AID. If there is no EF.DIR, say so and \
try what the ATR suggests.
3. In each application, read what reading commands reach: the files and their records, the \
data objects GET DATA returns. When a command fails, read its status word and change one \
thing at a time rather than guess.
4. Report in a table: each application and file, how you reached it, its size, what it holds \
(as ApduStudio decodes it, or as you read it), and the status words that refused you.

If a command that doesn't only read would tell more (a VERIFY, an authentication), say which \
and why before sending it: I answer in ApduStudio's window.",
    },
    Prompt {
        name: "write_library",
        title: "Write a library",
        description: "Write a JavaScript library and a decoder for a card, tried on it, with \
            a test script.",
        args: &[
            Arg {
                name: "card",
                description: "The card or the application, in a few words. Default: the \
                    card in the reader.",
                default: "the card in the reader",
            },
            Arg {
                name: "folder",
                description: "Where to write it. Default: a new subfolder of a library \
                    folder, asked for.",
                default: "a new subfolder of one of my library folders (ask me which)",
            },
        ],
        text: "\
Write an ApduStudio library for {card}, in {folder}: JavaScript modules that select the \
card's applications, read its files and decode what they hold, for scripts to import.

1. Explore the card first with ApduStudio's tools, with reading commands only, and say what \
you found before writing anything.
2. Try each function with eval before writing it to a file. The reference tool gives the API's \
declarations (apdustudio-cli init writes them as apdustudio.d.ts, for an editor); the \
reference with examples is docs/js-api.md in https://github.com/ialto/apdustudio.
3. Add a registered decoder (a module exporting decode(exchange, context)) so that the \
exchanges show the card's structures decoded, field by field.
4. Declare the card's own reading commands, if it has any, in the folder's apdustudio.json \
(none of the interindustry class or class FF, whose reading commands are known), and tell the \
person: an agent sends them without asking only once the person trusts them in ApduStudio's \
window.
5. Write a .js test script that uses the library and checks the card's answers with expect, \
and run it until it passes.

Keep the card's data out of the files: no key, PIN or personal data, only their structure.",
    },
    Prompt {
        name: "test_script",
        title: "Write a test script",
        description: "Turn a session's exchanges into a .apdu or .js test script, and run it.",
        args: &[Arg {
            name: "exchanges",
            description: "Which exchanges, by their numbers (12 to 30). Default: the \
                session's.",
            default: "the exchanges of this session",
        }],
        text: "\
Turn {exchanges} into an ApduStudio test script: a .apdu script if fixed commands and answers \
say it all, a .js script if it needs logic (a challenge to use, a cryptogram to compute, a \
loop).

1. Read them with the exchanges tool; keep the ones that matter and name each step.
2. Expect each answer: its status word, and the data that should not change. Let what changes \
from one run to the next (a challenge, a counter) pass with ? digits or a final *.
3. What depends on the person or the card (a PIN, a key, an AID) becomes a parameter of a .js \
script, or a placeholder of a .apdu script (<PIN, 4 bytes>), never a literal value.
4. Run it with the run tool and fix the script until it passes. If the card disagrees with \
what it should answer, tell me rather than change the expectation. Then show me the script.",
    },
    Prompt {
        name: "explain_exchange",
        title: "Explain an exchange",
        description: "Explain a command and the card's answer, field by field.",
        args: &[Arg {
            name: "exchange",
            description: "The exchange's number, or its command and answer in hex. Default: \
                the last one.",
            default: "the last exchange",
        }],
        text: "\
Explain {exchange} of this ApduStudio session (the exchanges tool gives them, numbered).

1. The command, field by field: class, instruction, P1 and P2, the data, Le. Name the \
command and the standard that defines it.
2. The answer: its data, decoded where you can (BER-TLV, records), and what its status word \
means.
3. Say what ISO/IEC 7816-4 defines and what it leaves to the card's issuer, and how sure you \
are of each meaning.
4. If it failed, give the likely causes and what to try next, reading commands first.",
    },
];

impl Prompt {
    /// Its text, each argument given (and not blank) in its place, the others' defaults.
    pub fn fill(&self, args: &Map<String, Value>) -> String {
        let mut text = self.text.to_string();
        for a in self.args {
            let given = args
                .get(a.name)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|v| !v.is_empty());
            text = text.replace(&format!("{{{}}}", a.name), given.unwrap_or(a.default));
        }
        text
    }

    /// Its text with the defaults: what the help shows, to copy.
    pub fn shown(&self) -> String {
        self.fill(&Map::new())
    }
}

/// The prompts as `prompts/list` gives them.
pub fn list() -> Vec<Value> {
    PROMPTS
        .iter()
        .map(|p| {
            let args: Vec<Value> = p
                .args
                .iter()
                .map(|a| json!({ "name": a.name, "description": a.description, "required": false }))
                .collect();
            json!({
                "name": p.name,
                "title": p.title,
                "description": p.description,
                "arguments": args,
            })
        })
        .collect()
}

/// `prompts/get`: the prompt's message, or why not.
pub fn get(params: &Value) -> Result<Value, String> {
    let Some(name) = params["name"].as_str() else {
        return Err("prompts/get needs a prompt's name".into());
    };
    let Some(p) = PROMPTS.iter().find(|p| p.name == name) else {
        return Err(format!("unknown prompt: {name}"));
    };
    let args = match &params["arguments"] {
        Value::Object(m) => m.clone(),
        Value::Null => Map::new(),
        _ => return Err("arguments must be an object".into()),
    };
    for (k, v) in &args {
        if !p.args.iter().any(|a| a.name == k) {
            let names: Vec<&str> = p.args.iter().map(|a| a.name).collect();
            return Err(format!(
                "unknown argument of {name}: {k} (its arguments: {})",
                names.join(", ")
            ));
        }
        if !v.is_string() && !v.is_null() {
            return Err(format!("{k} is text"));
        }
    }
    Ok(json!({
        "description": p.description,
        "messages": [{ "role": "user", "content": { "type": "text", "text": p.fill(&args) } }],
    }))
}
