//! uid → nome de usuário, de `/etc/passwd`.

use std::collections::HashMap;

use crate::HostRoot;

#[derive(Clone, Debug, Default)]
pub struct Users {
    names: HashMap<u32, String>,
}

pub fn parse_passwd(text: &str) -> HashMap<u32, String> {
    text.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split(':').collect();
            Some((f.get(2)?.parse().ok()?, f.first()?.to_string()))
        })
        .collect()
}

impl Users {
    pub fn load(host: &HostRoot) -> Self {
        Self { names: parse_passwd(&host.read_string("/etc/passwd").unwrap_or_default()) }
    }

    pub fn name(&self, uid: u32) -> String {
        self.names.get(&uid).cloned().unwrap_or_else(|| uid.to_string())
    }

    pub fn knows(&self, uid: u32) -> bool {
        self.names.contains_key(&uid)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passwd() {
        let u = super::parse_passwd("root:x:0:0:root:/root:/bin/bash\njpos:x:1000:1000::/home/jpos:/bin/bash\nruim\n");
        assert_eq!(u[&0], "root");
        assert_eq!(u[&1000], "jpos");
        assert_eq!(u.len(), 2);
    }
}
