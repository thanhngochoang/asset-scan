//! Reads the product list printed by Oracle's `opatch lsinventory`.

use crate::model::Software;
use crate::text::decode;

/// [`Software::scope`] of products found this way.
pub const SCOPE: &str = "Oracle";

pub fn parse(output: &[u8]) -> Vec<Software> {
    let mut products = Vec::new();
    let mut in_list = false;
    for line in decode(output).lines().map(str::trim_end) {
        if line.contains("Installed Top-level Products")
            || line.contains("インストールされた最上位製品")
        {
            in_list = true;
        } else if line.contains("products installed in this Oracle Home")
            || line.contains("の製品がインストールされています。")
        {
            in_list = false;
        } else if in_list && !line.is_empty() {
            // Name and version are separated by at least four spaces.
            let (name, version) = line.split_once("    ").unwrap_or((line, ""));
            products.push(Software {
                name: name.to_owned(),
                vendor: "Oracle Corporation".to_owned(),
                version: version.trim().to_owned(),
                scope: SCOPE.to_owned(),
                registry_key: name.to_owned(),
                ..Software::default()
            });
        }
    }
    products
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_product_list() {
        let output = "\
Oracle Home       : C:\\oracle\r
Installed Top-level Products (2): \r
\r
Oracle Database 12c                                  12.1.0.2.0\r
Oracle Something\r
There are 2 products installed in this Oracle Home.\r
Interim patches (1) :\r
";
        let products = parse(output.as_bytes());
        let found: Vec<_> = products
            .iter()
            .map(|p| (p.name.as_str(), p.version.as_str()))
            .collect();
        assert_eq!(
            found,
            [
                ("Oracle Database 12c", "12.1.0.2.0"),
                ("Oracle Something", "")
            ]
        );
    }
}
