//! 把模型输出的缩进 Markdown 列表解析成 (深度, 内容) 列表。

const MAX_DEPTH: usize = 4;
const MAX_BLOCK_CHARS: usize = 2000;

/// 解析模型输出。规则：
/// - `- `、`* `、`+ `、`1. ` 开头的行是一个块，缩进决定层级（2 或 4 个空格、Tab 都行）；
/// - 比上一个块的标记缩进更深、又不是列表项的行，接在上一个块后面换行；
/// - `#` 标题行和不缩进的普通段落各算一个顶层块；
/// - 层级跳级会被拉平，最深 4 级；空行和代码围栏标记会被丢掉。
pub fn parse(text: &str) -> Vec<(usize, String)> {
    let mut blocks: Vec<(usize, String)> = Vec::new();
    // 每一级列表标记所在的缩进宽度。
    let mut levels: Vec<usize> = Vec::new();
    let mut last_indent: Option<usize> = None;
    for raw in text.lines() {
        let line = raw.trim_end();
        if line.trim().is_empty() || line.trim_start().starts_with("```") {
            continue;
        }
        let indent = indent_width(line);
        let body = line.trim_start();
        if let Some(content) = list_item(body) {
            while levels.last().is_some_and(|&width| width > indent) {
                levels.pop();
            }
            if levels.last() != Some(&indent) {
                levels.push(indent);
            }
            let previous = blocks.last().map_or(0, |(depth, _)| *depth);
            let mut depth = (levels.len() - 1).min(MAX_DEPTH - 1);
            if blocks.is_empty() {
                depth = 0;
            } else if depth > previous + 1 {
                depth = previous + 1;
            }
            blocks.push((depth, content.to_string()));
            last_indent = Some(indent);
        } else if let Some(title) = heading(body) {
            levels.clear();
            blocks.push((0, title.to_string()));
            last_indent = None;
        } else if let (Some(marker), Some(last)) = (last_indent, blocks.last_mut())
            && indent > marker
        {
            last.1.push('\n');
            last.1.push_str(body);
        } else {
            levels.clear();
            blocks.push((0, body.to_string()));
            last_indent = None;
        }
    }
    for (_, content) in &mut blocks {
        if content.chars().count() > MAX_BLOCK_CHARS {
            *content = content.chars().take(MAX_BLOCK_CHARS).collect::<String>() + "…（已截断）";
        }
    }
    blocks.retain(|(_, content)| !content.trim().is_empty());
    blocks
}

fn indent_width(line: &str) -> usize {
    line.chars()
        .take_while(|c| c.is_whitespace())
        .map(|c| if c == '\t' { 4 } else { 1 })
        .sum()
}

fn list_item(body: &str) -> Option<&str> {
    for marker in ["- ", "* ", "+ "] {
        if let Some(rest) = body.strip_prefix(marker) {
            return Some(rest.trim());
        }
    }
    if body == "-" || body == "*" {
        return Some("");
    }
    let digits = body.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 && digits < 4 {
        let rest = &body[digits..];
        if let Some(rest) = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") ")) {
            return Some(rest.trim());
        }
    }
    None
}

fn heading(body: &str) -> Option<&str> {
    let hashes = body.chars().take_while(|&c| c == '#').count();
    if (1..=6).contains(&hashes) {
        body[hashes..].strip_prefix(' ').map(str::trim)
    } else {
        None
    }
}

/// 把 (深度, 内容) 列表还原成缩进 Markdown，复制到剪贴板时用。
#[cfg(test)]
pub fn to_markdown(blocks: &[(usize, String)]) -> String {
    blocks
        .iter()
        .map(|(depth, content)| {
            let indent = "  ".repeat(*depth);
            format!("{indent}- {}", content.replace('\n', &format!("\n{indent}  ")))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn depths(text: &str) -> Vec<(usize, &'static str)> {
        parse(text).into_iter().map(|(d, c)| (d, &*Box::leak(c.into_boxed_str()))).collect()
    }

    #[test]
    fn nested_lists_with_two_or_four_spaces() {
        let two = "- A\n  - B\n    - C\n- D";
        let four = "- A\n    - B\n        - C\n- D";
        let expected = vec![(0, "A"), (1, "B"), (2, "C"), (0, "D")];
        assert_eq!(depths(two), expected);
        assert_eq!(depths(four), expected);
        assert_eq!(depths("* A\n\t* B"), vec![(0, "A"), (1, "B")]);
    }

    #[test]
    fn continuation_lines_join_previous_block() {
        assert_eq!(depths("- 问题 #card\n  答案在下一行\n  - 子块"), vec![(0, "问题 #card\n答案在下一行"), (1, "子块")]);
    }

    #[test]
    fn headings_paragraphs_and_numbers() {
        let text = "## 总结\n一句话概括\n\n1. 第一点\n2. 第二点\n   - 细节";
        assert_eq!(
            depths(text),
            vec![(0, "总结"), (0, "一句话概括"), (0, "第一点"), (0, "第二点"), (1, "细节")]
        );
    }

    #[test]
    fn jumps_are_flattened_and_depth_capped() {
        assert_eq!(depths("      - 开头就缩进\n- A\n        - 跳了两级"), vec![(0, "开头就缩进"), (0, "A"), (1, "跳了两级")]);
        let deep = "- 1\n  - 2\n    - 3\n      - 4\n        - 5";
        assert_eq!(parse(deep).iter().map(|(d, _)| *d).collect::<Vec<_>>(), [0, 1, 2, 3, 3]);
    }

    #[test]
    fn keeps_links_and_timestamps_and_drops_fences() {
        let text = "```markdown\n- [[Rust]] 所有权 [03:15]\n  - #card 借用规则\n```";
        assert_eq!(depths(text), vec![(0, "[[Rust]] 所有权 [03:15]"), (1, "#card 借用规则")]);
    }

    #[test]
    fn long_blocks_are_cut_and_markdown_round_trips() {
        let long = "字".repeat(2100);
        let parsed = parse(&format!("- {long}"));
        assert!(parsed[0].1.ends_with("…（已截断）"));
        let blocks = vec![(0, "A".to_string()), (1, "B\n续".to_string())];
        assert_eq!(parse(&to_markdown(&blocks)), blocks);
    }
}
