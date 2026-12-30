use crate::owed::ProductService;

// How far a credential reaches into a product. No level holds another: `write` opens neither `read` nor `delete`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolLevel {
    Read,
    Write,
    Delete,
}

impl ToolLevel {
    pub const ALL: [Self; 3] = [Self::Read, Self::Write, Self::Delete];

    pub fn name(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::Delete => "delete",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Permission {
    product: ProductService,
    level: ToolLevel,
}

impl Permission {
    pub fn word(self) -> String {
        format!("{}:{}", self.product.name(), self.level.name())
    }
}

// What a key or a token opens, always in one order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolScope(Vec<Permission>);

impl ToolScope {
    // The products with tools for agents, which Journal has none of.
    pub const PRODUCTS: [ProductService; 2] = [ProductService::Roadmap, ProductService::Gym];

    pub fn every() -> Self {
        let permissions = Self::PRODUCTS.into_iter().flat_map(|product| {
            ToolLevel::ALL.into_iter().map(move |level| Permission { product, level })
        });
        Self(permissions.collect())
    }

    pub fn nothing() -> Self {
        Self(Vec::new())
    }

    // Everything of today where nothing is named, and None where what is named is nothing of today.
    pub fn asked(words: &str) -> Option<Self> {
        if words.split_ascii_whitespace().next().is_none() {
            return Some(Self::every());
        }

        Self::stored(words).unless_empty()
    }

    // A word that names nothing of today opens nothing.
    pub fn stored(words: &str) -> Self {
        let named: Vec<&str> = words.split_ascii_whitespace().collect();
        let every = Self::every().0.into_iter();
        Self(every.filter(|permission| named.contains(&permission.word().as_str())).collect())
    }

    // What both name, and None where that is nothing.
    pub fn within(&self, allowed: &Self) -> Option<Self> {
        let shared = self.0.iter().copied().filter(|permission| allowed.0.contains(permission));
        Self(shared.collect()).unless_empty()
    }

    pub fn words(&self) -> Vec<String> {
        self.0.iter().map(|permission| permission.word()).collect()
    }

    pub fn words_on(&self, product: ProductService) -> Vec<String> {
        let named = self.0.iter().filter(|permission| permission.product == product);
        named.map(|permission| permission.word()).collect()
    }

    pub fn text(&self) -> String {
        self.words().join(" ")
    }

    pub fn products(&self) -> Vec<ProductService> {
        let is_named = |product: &ProductService| {
            self.0.iter().any(|permission| permission.product == *product)
        };
        Self::PRODUCTS.into_iter().filter(is_named).collect()
    }

    fn unless_empty(self) -> Option<Self> {
        (!self.0.is_empty()).then_some(self)
    }
}

// The one address agents connect to, which every token is bound to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpResource {
    uri: String,
}

impl McpResource {
    pub fn new(uri: String) -> Self {
        Self { uri }
    }

    pub fn uri(&self) -> &str {
        &self.uri
    }

    // A request that names no resource means this one, since there is no other.
    pub fn is_asked_by(&self, resource: &str) -> bool {
        resource.is_empty() || self.is_named_by(resource)
    }

    // By its address or by the bare origin of it.
    pub fn is_named_by(&self, resource: &str) -> bool {
        let named = Self::canonical(resource);
        let own = Self::canonical(&self.uri);
        let authority = own.find("://").map_or(0, |scheme| scheme + 3);
        let origin =
            own[authority..].find('/').map_or(own.as_str(), |path| &own[..authority + path]);

        named == own || named == origin
    }

    // The scheme and host in lower case, with no fragment and no slash at the end.
    fn canonical(uri: &str) -> String {
        let whole = uri.split('#').next().unwrap_or_default().trim_end_matches('/');
        let authority = whole.find("://").map_or(0, |scheme| scheme + 3);
        let path = whole[authority..].find('/').map_or(whole.len(), |path| authority + path);

        format!("{}{}", whole[..path].to_ascii_lowercase(), &whole[path..])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scope_opens_what_it_names_of_today_in_one_order() {
        let asked = |words: &str| ToolScope::asked(words).map(|scope| scope.text());
        let every = "roadmap:read roadmap:write roadmap:delete gym:read gym:write gym:delete";
        let less = ToolScope::stored("gym:read roadmap:read");
        let writes = ToolScope::stored("gym:write");

        assert_eq!(asked(" "), Some(every.to_owned()));
        assert_eq!(
            asked("gym:write journal:read gym:read gym gym:write"),
            Some("gym:read gym:write".to_owned())
        );
        assert_eq!(asked("journal:read"), None);
        assert_eq!(ToolScope::every().within(&less), Some(less.clone()));
        assert_eq!(less.within(&writes), None);
        assert_eq!(writes.products(), [ProductService::Gym]);
    }

    #[test]
    fn a_resource_is_named_by_its_address_or_its_bare_origin() {
        let mcp = McpResource::new("https://windmill.example/mcp".to_owned());
        let named = [
            "https://windmill.example/mcp",
            "HTTPS://Windmill.example/mcp/#tools",
            "https://windmill.example",
            "https://windmill.example/",
        ];
        let foreign = [
            "https://windmill.example/MCP",
            "https://windmill.example/mcp/tools",
            "https://windmill.example.evil.example/mcp",
            "http://windmill.example/mcp",
            "windmill.example",
        ];

        assert_eq!(named.map(|resource| mcp.is_named_by(resource)), [true; 4]);
        assert_eq!(
            foreign.map(|resource| mcp.is_named_by(resource)),
            [false; 5]
        );
        assert!(mcp.is_asked_by("") && !mcp.is_named_by(""));
    }
}
