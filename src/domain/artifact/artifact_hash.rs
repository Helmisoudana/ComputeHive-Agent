#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ArtifactHash(pub String);
impl ArtifactHash {
    pub fn new(value: String) -> Result<Self, String> {
        let v = value.to_ascii_lowercase();
        if v.len() != 64 || !v.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("sha256 invalide".into());
        }
        Ok(Self(v))
    }
}
