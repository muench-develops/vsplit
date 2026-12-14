//! The agent configuration examples in the README must stay valid.

const README: &str = include_str!("../../../README.md");

fn fenced_blocks(lang: &str) -> Vec<String> {
    let open = format!("```{lang}");
    let mut blocks = Vec::new();
    let mut current: Option<String> = None;
    for line in README.lines() {
        match current.as_mut() {
            None if line.trim_end() == open => current = Some(String::new()),
            Some(_) if line.trim_end() == "```" => blocks.extend(current.take()),
            Some(block) => {
                block.push_str(line);
                block.push('\n');
            }
            None => {}
        }
    }
    blocks
}

#[test]
fn readme_mcp_json_examples_parse_and_start_vsplit_mcp() {
    let blocks = fenced_blocks("json");
    assert!(!blocks.is_empty(), "README has no json examples");
    for block in blocks {
        let config: serde_json::Value = serde_json::from_str(&block)
            .unwrap_or_else(|e| panic!("invalid JSON in README ({e}):\n{block}"));
        let command = config["mcpServers"]["vsplit"]["command"]
            .as_str()
            .unwrap_or_else(|| panic!("no mcpServers.vsplit.command:\n{block}"));
        assert!(command.ends_with("vsplit-mcp.exe"), "{command}");
    }
}

#[test]
fn readme_documents_every_agent_host() {
    for host in ["Claude Code", "Pi", "Microsoft Agent Framework", "Foundry"] {
        assert!(
            README.contains(&format!("### {host}")),
            "README misses a `### {host}` section"
        );
    }
    assert!(
        fenced_blocks("python")
            .iter()
            .any(|b| b.contains("MCPStdioTool") && b.contains("vsplit-mcp.exe")),
        "README misses the Agent Framework MCPStdioTool example"
    );
}
