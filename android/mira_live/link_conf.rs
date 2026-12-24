//! `link.conf`: where the relay is, and the phone's token for it.

use std::path::Path;

/// What `link.conf` says.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkConf {
    /// The relay's address for phones (`wss://relay.example/phone`).
    pub url: String,
    /// The relay's phone token.
    pub token: String,
    /// What the relay calls this phone.
    pub device: String,
}

/// Reads `link.conf` from `folder`: `None` if there is none.
pub fn read(folder: &Path) -> Result<Option<LinkConf>, String> {
    match std::fs::read_to_string(folder.join("link.conf")) {
        Ok(text) => parse(&text).map(Some),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.to_string()),
    }
}

/// Lines of `key=value`; blank lines and those starting with `#` are passed over.
pub fn parse(text: &str) -> Result<LinkConf, String> {
    let mut conf = LinkConf { url: String::new(), token: String::new(), device: "a phone".to_owned() };
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#')) {
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!("{line:?} is not key=value"));
        };
        let value = value.trim().to_owned();
        match key.trim() {
            "url" => conf.url = value,
            "token" => conf.token = value,
            "device" => conf.device = value,
            other => return Err(format!("{other:?} is not something link.conf says (url, token, device)")),
        }
    }
    if conf.url.is_empty() {
        return Err("link.conf names no url".to_owned());
    }
    Ok(conf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conf_is_read_and_a_wrong_one_is_refused() {
        let conf = parse("# where the relay is\nurl = ws://10.0.2.2:7890/phone\ntoken=abc\n\ndevice=Emulator\n").unwrap();
        assert_eq!(conf, LinkConf { url: "ws://10.0.2.2:7890/phone".into(), token: "abc".into(), device: "Emulator".into() });
        assert!(parse("token=abc").is_err());
        assert!(parse("url=x\nport=1").is_err());
    }
}
