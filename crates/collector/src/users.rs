//! UID → user name, from `/etc/passwd` (cached; reloaded when an unknown UID appears).

use std::collections::HashMap;
use std::time::{Duration, Instant};

#[derive(Debug, Default)]
pub struct Users {
    names: HashMap<u32, String>,
    loaded_at: Option<Instant>,
}

/// Parses `/etc/passwd` lines `name:x:uid:...`.
pub fn parse_passwd(text: &str) -> HashMap<u32, String> {
    text.lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let mut f = l.split(':');
            let name = f.next()?;
            let uid = f.nth(1)?.parse().ok()?;
            Some((uid, name.to_owned()))
        })
        .collect()
}

impl Users {
    pub fn name(&mut self, uid: u32) -> String {
        let missing = !self.names.contains_key(&uid);
        let reload = self
            .loaded_at
            .is_none_or(|t| missing && t.elapsed() > Duration::from_secs(10));
        if reload {
            if let Ok(t) = std::fs::read_to_string("/etc/passwd") {
                self.names = parse_passwd(&t);
            }
            self.loaded_at = Some(Instant::now());
        }
        self.names
            .get(&uid)
            .cloned()
            .unwrap_or_else(|| uid.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passwd() {
        let m = parse_passwd(
            "root:x:0:0:root:/root:/bin/bash\n# c\nalice:x:1000:1000::/home/a:/bin/sh\nbad\n",
        );
        assert_eq!(m.get(&0).map(String::as_str), Some("root"));
        assert_eq!(m.get(&1000).map(String::as_str), Some("alice"));
        assert_eq!(m.len(), 2);
    }
}
