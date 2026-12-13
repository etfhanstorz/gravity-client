use std::path::PathBuf;

pub fn root() -> PathBuf {
    if let Ok(p) = std::env::var("GRAVITY_HOME") {
        return PathBuf::from(p);
    }
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        // A test build of the public edition keeps its own folder.
        .join(option_env!("GRAVITY_DATA_NAME").unwrap_or("GravityClient"))
}

pub fn versions() -> PathBuf {
    root().join("versions")
}
pub fn libraries() -> PathBuf {
    root().join("libraries")
}
pub fn assets() -> PathBuf {
    root().join("assets")
}
pub fn runtimes() -> PathBuf {
    root().join("runtimes")
}
pub fn instances() -> PathBuf {
    root().join("instances")
}
pub fn natives(version_id: &str) -> PathBuf {
    root().join("natives").join(version_id)
}
pub fn cache() -> PathBuf {
    root().join("cache")
}

/// `group:artifact:version[:classifier][@ext]` -> relative library path.
pub fn maven_path(name: &str) -> Option<String> {
    let (coords, ext) = match name.split_once('@') {
        Some((c, e)) => (c, e),
        None => (name, "jar"),
    };
    let parts: Vec<&str> = coords.split(':').collect();
    if parts.len() < 3 {
        return None;
    }
    let (group, artifact, version) = (parts[0], parts[1], parts[2]);
    let file = match parts.get(3) {
        Some(classifier) => format!("{artifact}-{version}-{classifier}.{ext}"),
        None => format!("{artifact}-{version}.{ext}"),
    };
    Some(format!(
        "{}/{artifact}/{version}/{file}",
        group.replace('.', "/")
    ))
}

#[cfg(test)]
mod tests {
    #[test]
    fn maven() {
        assert_eq!(
            super::maven_path("net.fabricmc:fabric-loader:0.20.1").unwrap(),
            "net/fabricmc/fabric-loader/0.20.1/fabric-loader-0.20.1.jar"
        );
        assert_eq!(
            super::maven_path("com.mojang:jtracy:1.14.42:natives-windows").unwrap(),
            "com/mojang/jtracy/1.14.42/jtracy-1.14.42-natives-windows.jar"
        );
    }
}
