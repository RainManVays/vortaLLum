use crate::{check_cancel, Result};
use serde_json::{json, Value};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

fn tool(id: &str, name: &str, args: Value) -> Value {
    json!({"role":"assistant","content":"","tool_calls":[{"id":id,"type":"function",
        "function":{"name":name,"arguments":args.to_string()}}]})
}

pub fn reply(
    request: &Value,
    history: &[Value],
    emit: &mut dyn FnMut(&str, Value),
    cancel: &AtomicBool,
    enabled: &[Value],
) -> Result<Value> {
    let prompt = request["text"].as_str().unwrap_or_default();
    let lower = prompt.to_lowercase();
    let ru = match request["settings"]["locale"].as_str() {
        Some("en") => false,
        Some("ru") => true,
        _ => prompt.chars().any(|c| ('А'..='я').contains(&c)),
    };
    let choose = |a: &str, b: &str| if ru { a.to_owned() } else { b.to_owned() };
    let last = history.last().ok_or("no_prompt")?;
    let result = last["content"].as_str().unwrap_or_default().trim();
    let supports = |name: &str| enabled.iter().any(|t| t["function"]["name"] == name);
    let answer = if request["agent"] != true || enabled.is_empty() {
        format!("{} · {prompt}", choose("Демонстрация", "Demo"))
    } else if last["role"] == "user" {
        let command = prompt.trim();
        if command == "nproc" && supports("run_bash") {
            return Ok(tool("command", "run_bash", json!({"command":"nproc"})));
        }
        if command.starts_with("custom_") && supports(command) {
            return Ok(tool("command", command, json!({})));
        }
        if command == "nproc" || command.starts_with("custom_") {
            return Ok(json!({"role":"assistant","content":choose(
                "Команда недоступна. Проверьте инструменты и папку проекта.",
                "Command unavailable. Check tools and project folder."
            )}));
        }
        if supports("ask_user_question")
            && (lower.contains("вопрос") || lower.contains("question") || enabled.len() == 1)
        {
            return Ok(tool(
                "question",
                "ask_user_question",
                json!({
                    "question": choose("Какой формат ответа вы предпочитаете?", "What answer format do you prefer?"),
                    "options":[choose("Краткий","Brief"),choose("Подробный","Detailed")]
                }),
            ));
        }
        if supports("todowrite")
            && (lower.contains("план") || lower.contains("plan") || enabled.len() == 1)
        {
            return Ok(tool(
                "tasks",
                "todowrite",
                json!({"todos":[
                    {"content":choose("Изучить задачу","Review the task"),"status":"completed"},
                    {"content":choose("Проверить результат","Verify the result"),"status":"in_progress"}
                ]}),
            ));
        }
        if supports("read_file") {
            return Ok(tool("call_1", "read_file", json!({"path":"пример.txt"})));
        }
        choose("Чтение файла отключено.", "File reading is disabled.")
    } else if last["tool_call_id"] == "question" {
        format!("{} · {result}", choose("Ваш ответ", "Your answer"))
    } else if last["tool_call_id"] == "tasks" {
        choose("Составил план из двух шагов.", "Created a two-step plan.")
    } else if result == "Denied by user." {
        choose("Действие отклонено.", "Action declined.")
    } else if last["tool_call_id"] == "command" {
        if let Ok(report) = serde_json::from_str::<Value>(result) {
            let output = report["stdout"].as_str().unwrap_or("").trim();
            if output.is_empty() || report["exit_code"] != 0 {
                result.to_owned()
            } else {
                output.to_owned()
            }
        } else {
            result.to_owned()
        }
    } else if result.starts_with("Error: ") {
        format!(
            "{} {result}",
            choose("Проверьте пример.txt.", "Check пример.txt.")
        )
    } else if last["tool_call_id"] == "call_2" {
        choose("Файл пример.txt изменён.", "Updated пример.txt.")
    } else if ["измен", "замен", "edit", "change", "replace", "запиш"]
        .iter()
        .any(|s| lower.contains(s))
    {
        if !supports("replace_in_file") {
            return Err("permission_denied".into());
        }
        let numbers = prompt
            .split(|c: char| !c.is_ascii_digit())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>();
        let old = if numbers.len() > 1 { numbers[0] } else { "42" };
        let new = numbers.last().copied().unwrap_or("43");
        return Ok(tool(
            "call_2",
            "replace_in_file",
            json!({"path":"пример.txt","old_str":old,"new_str":new}),
        ));
    } else {
        format!("{} {result}.", choose("В файле", "The file contains"))
    };
    let mut chars = answer.chars().peekable();
    let chunk_size = (answer.len() / 64).max(8);
    while chars.peek().is_some() {
        check_cancel(cancel)?;
        let text: String = chars.by_ref().take(chunk_size).collect();
        emit("message.delta", json!({"text":text}));
        std::thread::sleep(Duration::from_millis(32));
    }
    Ok(json!({"role":"assistant","content":answer}))
}
