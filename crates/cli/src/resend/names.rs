const APEX: [&str; 2] = ["", "@"];
const SHORTEST_ZONE: usize = 2;

pub fn whole(name: &str, domain: &str) -> String {
    if APEX.contains(&name) || name == domain {
        return domain.to_owned();
    }
    if name.ends_with(&format!(".{domain}")) {
        return name.to_owned();
    }
    let labels: Vec<&str> = domain.split('.').collect();
    let zones = labels.len().saturating_sub(SHORTEST_ZONE);
    let shared = (1..=zones).rev().find(|&count| {
        let below = labels[..count].join(".");
        name == below || name.ends_with(&format!(".{below}"))
    });
    let zone = labels[shared.unwrap_or(0)..].join(".");
    format!("{name}.{zone}")
}

#[cfg(test)]
mod tests;
