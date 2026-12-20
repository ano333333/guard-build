use ra_ap_cfg::{CfgExpr, CfgOptions};
use ra_ap_intern::Symbol;
use ra_ap_syntax::{AstNode, SyntaxNode, WalkEvent, ast};

/// Convert Cargo build-script variables into rust-analyzer configuration.
pub fn cargo_cfg(vars: impl IntoIterator<Item = (String, String)>) -> CfgOptions {
    let mut cfg = CfgOptions::default();
    for (key, value) in vars {
        let Some(key) = key.strip_prefix("CARGO_CFG_") else {
            continue;
        };
        if key == "TEST" {
            continue;
        }
        let empty_value = matches!(key, "TARGET_ENV" | "TARGET_ABI");
        let key = Symbol::intern(&key.to_ascii_lowercase());
        if value.is_empty() && !empty_value {
            cfg.insert_atom(key);
        } else {
            for v in value.split(',') {
                cfg.insert_key_value(key.clone(), Symbol::intern(v));
            }
        }
    }
    cfg
}

// HIR excludes inactive items but their syntax (including imports) is still present.
pub fn active(root: &SyntaxNode, cfg: &CfgOptions) -> Vec<SyntaxNode> {
    let mut nodes = vec![];
    let mut walk = root.preorder();
    while let Some(event) = walk.next() {
        let WalkEvent::Enter(node) = event else {
            continue;
        };
        if let Some(attr) = ast::Attr::cast(node.clone()) {
            if attr.simple_name().as_deref() == Some("serde") {
                nodes.push(node)
            }
            walk.skip_subtree();
            continue;
        }
        if ast::Visibility::can_cast(node.kind())
            || node.children().filter_map(ast::Attr::cast).any(|a| {
                if a.path()
                    .and_then(|p| p.segment())
                    .is_some_and(|s| s.to_string() == "test")
                {
                    return true;
                }
                a.syntax()
                    .children()
                    .find_map(ast::CfgMeta::cast)
                    .and_then(|m| m.cfg_predicate())
                    .is_some_and(|p| cfg.check(&CfgExpr::parse_from_ast(p)) == Some(false))
            })
        {
            walk.skip_subtree();
            continue;
        }
        if ast::Path::can_cast(node.kind())
            || ast::MethodCallExpr::can_cast(node.kind())
            || ast::ExternCrate::can_cast(node.kind())
            || ast::UseTree::can_cast(node.kind())
            || ast::MacroCall::can_cast(node.kind())
        {
            nodes.push(node)
        }
    }
    nodes
}
