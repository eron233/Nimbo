//! Trusted process command-line parsing, independent of the web engine.
use std::path::PathBuf;

const USAGE: &str = "Uso: nimbo [--private] [--profile PASTA] [--import-history ARQUIVO_JSON] [ENDEREÇO...]";

#[derive(Default)]
pub(crate) struct Arguments {
    pub(crate) private: bool,
    pub(crate) profile: Option<PathBuf>,
    pub(crate) import_history: Option<PathBuf>,
    pub(crate) open: Vec<String>,
}

pub(crate) fn arguments(mut args: impl Iterator<Item = String>) -> Result<Arguments, String> {
    let mut parsed = Arguments::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--private" => parsed.private = true,
            "--profile" => parsed.profile = Some(args.next().filter(|path| !path.starts_with("--")).ok_or("--profile precisa de uma pasta")?.into()),
            "--import-history" => {
                if parsed.import_history.is_some() {
                    return Err("Escolha apenas um arquivo para --import-history.".into());
                }
                let path = args.next().filter(|path| !path.starts_with("--"))
                    .ok_or("--import-history precisa de um arquivo JSON da exportação do Chrome")?;
                parsed.import_history = Some(path.into());
            }
            _ if arg.starts_with("--") => return Err(format!("opção desconhecida: {arg}\n{USAGE}")),
            _ => parsed.open.push(arg),
        }
    }
    if parsed.private && parsed.import_history.is_some() {
        return Err("Importação de histórico indisponível no modo privado.".into());
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Arguments, String> {
        arguments(args.iter().map(|s| s.to_string()))
    }

    #[test]
    fn reads_options_and_addresses() {
        let args = parse(&["--private", "a.example", "--profile", "/tmp/x", "b.example"]).unwrap();
        assert!(args.private);
        assert_eq!(args.profile, Some("/tmp/x".into()));
        assert_eq!(args.open, ["a.example", "b.example"]);
    }

    #[test]
    fn imports_only_explicitly_named_history_file() {
        let args = parse(&["--profile", "Synthetic", "--import-history", "History.json"]).unwrap();
        assert_eq!(args.import_history, Some("History.json".into()));
        assert!(parse(&["--import-history"]).is_err());
        assert!(parse(&["--import-history", "--private"]).is_err());
        assert!(parse(&["--private", "--import-history", "History.json"]).is_err());
        assert!(parse(&["--import-history", "History.json", "--private"]).is_err());
        assert!(parse(&["--import-history", "one.json", "--import-history", "two.json"]).is_err());
        assert!(parse(&[]).unwrap().import_history.is_none());
    }

    #[test]
    fn rejects_unknown_or_incomplete_options() {
        assert!(parse(&["--nope"]).is_err());
        assert!(parse(&["--profile"]).is_err());
        assert!(parse(&["--profile", "--import-history", "History.json"]).is_err());
    }
}
