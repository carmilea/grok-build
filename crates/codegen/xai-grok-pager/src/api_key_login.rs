//! Real `gz login --provider` flow. Secrets cross only stdin/TTY, validation, and auth.json.

use std::io::{IsTerminal, Read as _, Write as _};

use anyhow::{Context, Result, bail};
use xai_grok_login::provider_api_key::{KeyValidation, ProviderApiKeySpec, store_provider_api_key};

pub struct ProviderLoginOptions {
    pub provider: String,
    pub base_url: Option<String>,
    pub model: Option<String>,
    pub api_key_stdin: bool,
}

pub async fn run(options: ProviderLoginOptions) -> Result<()> {
    let interactive = !options.api_key_stdin;
    let base_url = match options.base_url {
        Some(url) => Some(url),
        None if interactive => prompt_plain("Base URL (leave blank for the provider default): ")?,
        None => None,
    };
    let model = match options.model {
        Some(model) => Some(model),
        None if interactive => {
            prompt_plain("Default model (leave blank for the provider default): ")?
        }
        None => None,
    };
    let spec =
        ProviderApiKeySpec::resolve(&options.provider, base_url.as_deref(), model.as_deref())?;
    let api_key = if options.api_key_stdin {
        let mut input = String::new();
        std::io::stdin()
            .take(16 * 1024 + 2)
            .read_to_string(&mut input)
            .context("read API key from stdin")?;
        input
    } else {
        read_masked_api_key(&spec.display_name)?
    };
    login_with_key(&spec, &api_key).await
}

async fn login_with_key(spec: &ProviderApiKeySpec, api_key: &str) -> Result<()> {
    let validation = spec.validate(api_key).await?;
    let home = xai_grok_shell::util::grok_home::grok_home();
    store_provider_api_key(&home, &spec.provider_id, api_key)?;
    xai_grok_shell::util::config::persist_provider_login(
        spec.provider_id.clone(),
        spec.base_url.clone(),
        spec.default_model.clone(),
        spec.env_key.map(str::to_owned),
        spec.api_backend.to_owned(),
        spec.auth_scheme.to_owned(),
    )
    .await?;
    println!(
        "Stored {} API key ending in {}.",
        spec.display_name,
        suffix(api_key.trim())
    );
    match validation {
        KeyValidation::Validated => {
            println!("Key validated. Default model: {}", spec.default_model)
        }
        KeyValidation::Unchecked => println!(
            "No free validation endpoint is available; the key was stored unchecked. Default model: {}",
            spec.default_model
        ),
    }
    Ok(())
}

fn suffix(key: &str) -> String {
    if key.chars().count() <= 4 {
        return "****".to_owned();
    }
    key.chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect()
}

fn prompt_plain(prompt: &str) -> Result<Option<String>> {
    if !std::io::stdin().is_terminal() {
        return Ok(None);
    }
    eprint!("{prompt}");
    std::io::stderr().flush()?;
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    let answer = answer.trim().to_owned();
    Ok((!answer.is_empty()).then_some(answer))
}

fn read_masked_api_key(provider: &str) -> Result<String> {
    if !std::io::stdin().is_terminal() {
        bail!("stdin is not a terminal; use --api-key-stdin");
    }
    let _echo = EchoGuard::new().context("disable terminal echo before API-key input")?;
    eprint!("API key for {provider}: ");
    std::io::stderr().flush()?;
    let mut key = String::new();
    std::io::stdin().read_line(&mut key)?;
    eprintln!();
    Ok(key)
}

#[cfg(unix)]
struct EchoGuard(libc::termios);

#[cfg(unix)]
impl EchoGuard {
    fn new() -> std::io::Result<Self> {
        let mut original = std::mem::MaybeUninit::<libc::termios>::uninit();
        if unsafe { libc::tcgetattr(libc::STDIN_FILENO, original.as_mut_ptr()) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        let original = unsafe { original.assume_init() };
        let mut no_echo = original;
        no_echo.c_lflag &= !(libc::ECHO | libc::ECHONL);
        if unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &no_echo) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(Self(original))
    }
}

#[cfg(unix)]
impl Drop for EchoGuard {
    fn drop(&mut self) {
        unsafe {
            libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &self.0);
        }
    }
}

#[cfg(not(unix))]
struct EchoGuard;

#[cfg(not(unix))]
impl EchoGuard {
    fn new() -> std::io::Result<Self> {
        crossterm::terminal::enable_raw_mode()?;
        Ok(Self)
    }
}

#[cfg(not(unix))]
impl Drop for EchoGuard {
    fn drop(&mut self) {
        let _ = crossterm::terminal::disable_raw_mode();
    }
}

#[cfg(test)]
mod tests {
    use super::suffix;

    #[test]
    fn suffix_is_unicode_safe_and_bounded() {
        assert_eq!(suffix("secret"), "cret");
        assert_eq!(suffix("tiny"), "****");
        assert_eq!(suffix("ééééé"), "éééé");
    }
}
