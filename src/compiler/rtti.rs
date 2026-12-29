use std::path::Path;

use super::error::{CompileError, CompileResult};

pub struct RttiClass {
    pub name: String,
    pub base: Option<String>,
    pub properties: Vec<(String, String)>,
}

pub struct RttiEnum {
    pub name: String,
    pub options: Vec<(String, i32)>,
}

#[derive(Default)]
pub struct Rtti {
    pub classes: Vec<RttiClass>,
    pub enums: Vec<RttiEnum>,
    pub simple_types: Vec<String>,
}

const ROOT_CLASSES: [&str; 2] = ["IScriptable", "ISerializable"];

impl RttiClass {
    pub fn is_struct(&self) -> bool {
        self.base.is_none() && !ROOT_CLASSES.contains(&self.name.as_str())
    }
}

pub fn load(path: &Path) -> CompileResult<Rtti> {
    let text = std::fs::read_to_string(path).map_err(|error| {
        CompileError::in_file(
            path.to_path_buf(),
            format!("failed to read RTTI dump: {error}"),
        )
    })?;
    let mut rtti = Rtti::default();
    let mut function_depth = 0;
    let mut skip_options = false;

    for (line_index, line) in text.lines().enumerate() {
        let line_number = (line_index + 1) as u32;
        let line = line.trim();

        if line.starts_with("<function") || line.starts_with("<globalFunction") {
            if !line.ends_with("/>") {
                function_depth += 1;
            }
            continue;
        }
        if line.starts_with("</function") || line.starts_with("</globalFunction") {
            if function_depth == 0 {
                return Err(rtti_error(
                    path,
                    line_number,
                    "unexpected closing function tag",
                ));
            }
            function_depth -= 1;
            continue;
        }
        if function_depth > 0 {
            continue;
        }

        if line.starts_with("<class ") {
            rtti.classes.push(RttiClass {
                name: attribute(line, "Name")
                    .ok_or_else(|| rtti_error(path, line_number, "class without Name"))?,
                base: attribute(line, "BaseClass"),
                properties: Vec::new(),
            });
        } else if line.starts_with("<simple ") {
            rtti.simple_types.push(
                attribute(line, "Name")
                    .ok_or_else(|| rtti_error(path, line_number, "simple without Name"))?,
            );
        } else if line.starts_with("<property ") {
            let class = rtti.classes.last_mut().ok_or_else(|| {
                rtti_error(path, line_number, "property outside class")
            })?;
            class.properties.push((
                attribute(line, "Name").ok_or_else(|| {
                    rtti_error(path, line_number, "property without Name")
                })?,
                attribute(line, "Type").ok_or_else(|| {
                    rtti_error(path, line_number, "property without Type")
                })?,
            ));
        } else if line.starts_with("<enum ") {
            skip_options = attribute(line, "IsScripted").as_deref() == Some("true");
            if skip_options {
                continue;
            }
            rtti.enums.push(RttiEnum {
                name: attribute(line, "Name")
                    .ok_or_else(|| rtti_error(path, line_number, "enum without Name"))?,
                options: Vec::new(),
            });
        } else if line.starts_with("<option ") && !skip_options {
            let option = rtti.enums.last_mut().ok_or_else(|| {
                rtti_error(path, line_number, "option outside enum")
            })?;
            let value = attribute(line, "Value")
                .and_then(|value| value.parse().ok())
                .ok_or_else(|| {
                    rtti_error(path, line_number, "option without numeric Value")
                })?;
            option.options.push((
                attribute(line, "Name").ok_or_else(|| {
                    rtti_error(path, line_number, "option without Name")
                })?,
                value,
            ));
        }
    }

    if function_depth != 0 {
        let line = text.lines().count().max(1) as u32;
        return Err(rtti_error(path, line, "unterminated function block"));
    }

    Ok(rtti)
}

fn rtti_error(path: &Path, line: u32, message: impl Into<String>) -> CompileError {
    CompileError::at(path.to_path_buf(), line, message)
}

fn attribute(line: &str, key: &str) -> Option<String> {
    let marker = format!(" {key}=\"");
    let start = line.find(&marker)? + marker.len();
    let end = start + line[start..].find('"')?;

    Some(
        line[start..end]
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&amp;", "&"),
    )
}
