use std::ffi::OsString;
use std::path::PathBuf;

pub const MAX_THREADS: usize = 256;
pub const DEFAULT_MAX_THREADS: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PromptMode {
    Default,
    Force,
    Interactive,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EntryType {
    File,
    Directory,
    Symlink,
}

pub struct Options {
    pub mode: PromptMode,
    pub recursive: bool,
    pub dir: bool,
    pub verbose: bool,
    pub json: bool,
    pub dry_run: bool,
    pub threads: usize,
    pub one_file_system: bool,
    pub no_preserve_root: bool,
    pub older_than: Option<String>,
    pub newer_than: Option<String>,
    pub size: Option<String>,
    pub empty: bool,
    pub entry_types: Vec<EntryType>,
    pub operands: Vec<PathBuf>,
}

#[derive(Clone, Copy)]
pub enum CompletionShell {
    Bash,
    Zsh,
    Fish,
}

pub enum Invocation {
    Help,
    Version,
    Completions(CompletionShell),
    Run(Options),
}

pub fn default_threads() -> usize {
    std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(4)
        .min(DEFAULT_MAX_THREADS)
}

fn parse_threads(value: &str) -> Result<usize, String> {
    let threads = value
        .parse::<usize>()
        .map_err(|_| format!("invalid thread count: '{value}'"))?;
    if threads == 0 || threads > MAX_THREADS {
        return Err(format!("thread count must be between 1 and {MAX_THREADS}"));
    }
    Ok(threads)
}

fn parse_types(value: &str) -> Result<Vec<EntryType>, String> {
    let mut types = Vec::new();
    for part in value.split(',') {
        let part = part.trim();
        match part {
            "f" | "file" => types.push(EntryType::File),
            "d" | "dir" | "directory" => types.push(EntryType::Directory),
            "l" | "symlink" => types.push(EntryType::Symlink),
            other => return Err(format!("invalid type '{other}': expected f, d, or l")),
        }
    }
    Ok(types)
}

fn take_value(
    inline: Option<&str>,
    iterator: &mut impl Iterator<Item = OsString>,
    flag: &str,
) -> Result<OsString, String> {
    match inline {
        Some(value) if !value.is_empty() => Ok(OsString::from(value)),
        _ => iterator
            .next()
            .ok_or_else(|| format!("option {flag} requires a value")),
    }
}

fn parse_long(
    option: &str,
    iterator: &mut impl Iterator<Item = OsString>,
    state: &mut ParseState,
) -> Result<Option<Invocation>, String> {
    let (name, inline_value) = match option.split_once('=') {
        Some((name, value)) => (name, Some(value)),
        None => (option, None),
    };

    match name {
        "force" => {
            state.mode = PromptMode::Force;
            Ok(None)
        }
        "interactive" => {
            state.mode = PromptMode::Interactive;
            Ok(None)
        }
        "recursive" => {
            state.recursive = true;
            Ok(None)
        }
        "dir" => {
            state.dir = true;
            Ok(None)
        }
        "verbose" => {
            state.verbose = true;
            Ok(None)
        }
        "json" => {
            state.json = true;
            Ok(None)
        }
        "dry-run" => {
            state.dry_run = true;
            Ok(None)
        }
        "one-file-system" | "xdev" => {
            state.one_file_system = true;
            Ok(None)
        }
        "no-preserve-root" => {
            state.no_preserve_root = true;
            Ok(None)
        }
        "older-than" => {
            let value = take_value(inline_value, iterator, "--older-than")?;
            let value = value
                .to_str()
                .ok_or_else(|| "--older-than requires a UTF-8 age or date".to_string())?;
            state.older_than = Some(value.to_string());
            Ok(None)
        }
        "newer-than" => {
            let value = take_value(inline_value, iterator, "--newer-than")?;
            let value = value
                .to_str()
                .ok_or_else(|| "--newer-than requires a UTF-8 age or date".to_string())?;
            state.newer_than = Some(value.to_string());
            Ok(None)
        }
        "size" => {
            let value = take_value(inline_value, iterator, "--size")?;
            let value = value
                .to_str()
                .ok_or_else(|| "--size requires a UTF-8 size".to_string())?;
            state.size = Some(value.to_string());
            Ok(None)
        }
        "empty" => {
            state.empty = true;
            Ok(None)
        }
        "type" => {
            let value = take_value(inline_value, iterator, "--type")?;
            let value = value
                .to_str()
                .ok_or_else(|| "--type requires f, d, or l".to_string())?;
            state.entry_types.extend(parse_types(value)?);
            Ok(None)
        }
        "threads" => {
            let value = take_value(inline_value, iterator, "--threads")?;
            let value = value
                .to_str()
                .ok_or_else(|| "--threads requires a numeric value".to_string())?;
            state.threads = Some(parse_threads(value)?);
            Ok(None)
        }
        "generate-completions" => {
            let value = take_value(inline_value, iterator, "--generate-completions")?;
            let value = value
                .to_str()
                .ok_or_else(|| "--generate-completions requires bash, zsh, or fish".to_string())?;
            let shell = match value {
                "bash" => CompletionShell::Bash,
                "zsh" => CompletionShell::Zsh,
                "fish" => CompletionShell::Fish,
                other => {
                    return Err(format!(
                        "unsupported shell '{other}': expected bash, zsh, or fish"
                    ));
                }
            };
            Ok(Some(Invocation::Completions(shell)))
        }
        "help" => Ok(Some(Invocation::Help)),
        "version" => Ok(Some(Invocation::Version)),
        other => Err(format!("unknown option: '--{other}'")),
    }
}

fn parse_short(
    cluster: &str,
    iterator: &mut impl Iterator<Item = OsString>,
    state: &mut ParseState,
) -> Result<Option<Invocation>, String> {
    let chars: Vec<char> = cluster.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        let flag = chars[index];
        match flag {
            'f' => state.mode = PromptMode::Force,
            'i' => state.mode = PromptMode::Interactive,
            'r' | 'R' => state.recursive = true,
            'd' => state.dir = true,
            'v' => state.verbose = true,
            'h' => return Ok(Some(Invocation::Help)),
            'V' => return Ok(Some(Invocation::Version)),
            't' | 'j' => {
                let inline: String = chars[index + 1..].iter().collect();
                let inline = (!inline.is_empty()).then_some(inline.as_str());
                let name = if flag == 't' { "--type" } else { "--threads" };
                let value = take_value(inline, iterator, name)?;
                if flag == 't' {
                    let value = value
                        .to_str()
                        .ok_or_else(|| "--type requires f, d, or l".to_string())?;
                    state.entry_types.extend(parse_types(value)?);
                } else {
                    let value = value
                        .to_str()
                        .ok_or_else(|| "--threads requires a numeric value".to_string())?;
                    state.threads = Some(parse_threads(value)?);
                }
                return Ok(None);
            }
            other => return Err(format!("unknown option: '-{other}'")),
        }
        index += 1;
    }
    Ok(None)
}

struct ParseState {
    mode: PromptMode,
    recursive: bool,
    dir: bool,
    verbose: bool,
    json: bool,
    dry_run: bool,
    threads: Option<usize>,
    one_file_system: bool,
    no_preserve_root: bool,
    older_than: Option<String>,
    newer_than: Option<String>,
    size: Option<String>,
    empty: bool,
    entry_types: Vec<EntryType>,
}

pub fn parse(arguments: impl Iterator<Item = OsString>) -> Result<Invocation, String> {
    let mut iterator = arguments.peekable();
    let mut state = ParseState {
        mode: PromptMode::Default,
        recursive: false,
        dir: false,
        verbose: false,
        json: false,
        dry_run: false,
        threads: None,
        one_file_system: false,
        no_preserve_root: false,
        older_than: None,
        newer_than: None,
        size: None,
        empty: false,
        entry_types: Vec::new(),
    };
    let mut operands: Vec<PathBuf> = Vec::new();
    let mut options_ended = false;

    while let Some(argument) = iterator.next() {
        if options_ended {
            operands.push(PathBuf::from(argument));
            continue;
        }

        let text = argument.to_string_lossy();
        if text == "--" {
            options_ended = true;
            continue;
        }
        if let Some(long) = text.strip_prefix("--") {
            if let Some(invocation) = parse_long(long, &mut iterator, &mut state)? {
                return Ok(invocation);
            }
            continue;
        }
        if text.starts_with('-') && text.len() > 1 {
            if let Some(invocation) = parse_short(&text[1..], &mut iterator, &mut state)? {
                return Ok(invocation);
            }
            continue;
        }
        operands.push(PathBuf::from(argument));
    }

    if operands.is_empty() {
        return Err("missing operand".to_string());
    }

    Ok(Invocation::Run(Options {
        mode: state.mode,
        recursive: state.recursive,
        dir: state.dir,
        verbose: state.verbose,
        json: state.json,
        dry_run: state.dry_run,
        threads: state.threads.unwrap_or_else(default_threads),
        one_file_system: state.one_file_system,
        no_preserve_root: state.no_preserve_root,
        older_than: state.older_than,
        newer_than: state.newer_than,
        size: state.size,
        empty: state.empty,
        entry_types: state.entry_types,
        operands,
    }))
}

pub fn help() -> &'static str {
    "Usage: frm [OPTION]... FILE...

Remove files and directories safely and in parallel.

  -f, --force                 ignore missing operands and never prompt
  -i, --interactive           prompt before every removal
  -r, -R, --recursive         remove directories and their contents recursively
  -d, --dir                   remove empty directories
  -v, --verbose               explain what is being removed
      --json                  emit machine-readable JSON events
      --dry-run               show what would be removed without changing anything
  -j, --threads=N             worker threads (default: available CPUs, max 8)
      --one-file-system       skip directories on other filesystems
      --no-preserve-root      allow removing /, $HOME, or the current directory
      --older-than AGE|DATE   only remove entries modified before AGE or DATE
      --newer-than AGE|DATE   only remove entries modified after AGE or DATE
      --size SIZE             remove matching regular files (+10M, -500K, 1G)
      --empty                 match empty files and empty directories
  -t, --type TYPE             match type f, d, or l (repeat or comma-separate)
      --generate-completions=SHELL
                              print shell completions (bash, zsh, fish)
  -h, --help                  display this help and exit
  -V, --version               output version information and exit
"
}

pub fn completions(shell: CompletionShell) -> &'static str {
    match shell {
        CompletionShell::Bash => BASH_COMPLETIONS,
        CompletionShell::Zsh => ZSH_COMPLETIONS,
        CompletionShell::Fish => FISH_COMPLETIONS,
    }
}

const BASH_COMPLETIONS: &str = r#"_frm() {
    local cur prev
    cur="${COMP_WORDS[COMP_CWORD]}"
    prev="${COMP_WORDS[COMP_CWORD-1]}"

    case "$prev" in
        -j|--threads|--generate-completions|--older-than|--newer-than|--size)
            return 0
            ;;
        -t|--type)
            COMPREPLY=( $(compgen -W "f d l file dir directory symlink" -- "$cur") )
            return 0
            ;;
    esac

    if [[ "$cur" == -* ]]; then
        COMPREPLY=( $(compgen -W "-f --force -i --interactive -r -R --recursive -d --dir -v --verbose --json --dry-run -j --threads --one-file-system --no-preserve-root --older-than --newer-than --size --empty -t --type --generate-completions -h --help -V --version" -- "$cur") )
        return 0
    fi

    COMPREPLY=( $(compgen -f -- "$cur") )
}
complete -F _frm frm
"#;

const ZSH_COMPLETIONS: &str = r#"#compdef frm

_arguments \
    '(-i --interactive)'{-f,--force}'[ignore missing operands and never prompt]' \
    '(-f --force)'{-i,--interactive}'[prompt before every removal]' \
    '(-r -R --recursive)'{-r,-R,--recursive}'[remove directories recursively]' \
    '-d[remove empty directories]' \
    '--dir[remove empty directories]' \
    '-v[explain what is being removed]' \
    '--verbose[explain what is being removed]' \
    '--json[emit machine-readable JSON events]' \
    '--dry-run[show what would be removed without changing anything]' \
    '(-j --threads)'{-j,--threads}'[worker threads]:threads:' \
    '--one-file-system[skip directories on other filesystems]' \
    '--no-preserve-root[allow removing /, HOME, or cwd]' \
    '--older-than=[only remove entries older than AGE or DATE]:age|date:' \
    '--newer-than=[only remove entries newer than AGE or DATE]:age|date:' \
    '--size=[remove matching regular files]:size:' \
    '--empty[match empty files and directories]' \
    '(-t --type)'{-t,--type}'[match entry type]:type:(f d l)' \
    '--generate-completions=[print shell completions]:shell:(bash zsh fish)' \
    '(-h --help)'{-h,--help}'[display help]' \
    '(-V --version)'{-V,--version}'[output version]' \
    '*:file:_files'

_frm "$@"
"#;

const FISH_COMPLETIONS: &str = r#"complete -c frm -s f -l force -d 'Ignore missing operands and never prompt'
complete -c frm -s i -l interactive -d 'Prompt before every removal'
complete -c frm -s r -s R -l recursive -d 'Remove directories recursively'
complete -c frm -s d -l dir -d 'Remove empty directories'
complete -c frm -s v -l verbose -d 'Explain what is being removed'
complete -c frm -l json -d 'Emit machine-readable JSON events'
complete -c frm -l dry-run -d 'Show what would be removed without changing anything'
complete -c frm -s j -l threads -r -d 'Worker threads'
complete -c frm -l one-file-system -d 'Skip directories on other filesystems'
complete -c frm -l no-preserve-root -d 'Allow removing /, HOME, or cwd'
complete -c frm -l older-than -r -d 'Only remove entries older than AGE or DATE'
complete -c frm -l newer-than -r -d 'Only remove entries newer than AGE or DATE'
complete -c frm -l size -r -d 'Remove matching regular files'
complete -c frm -l empty -d 'Match empty files and directories'
complete -c frm -s t -l type -x -a 'f d l file dir directory symlink' -d 'Match entry type'
complete -c frm -l generate-completions -r -a 'bash zsh fish' -d 'Print shell completions'
complete -c frm -s h -l help -d 'Display help'
complete -c frm -s V -l version -d 'Output version'
complete -c frm -F
"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_args(args: &[&str]) -> Result<Invocation, String> {
        parse(args.iter().map(OsString::from))
    }

    fn run_options(args: &[&str]) -> Options {
        let Invocation::Run(options) = parse_args(args).unwrap() else {
            panic!("expected run invocation");
        };
        options
    }

    #[test]
    fn parses_operands_and_last_mode_wins() {
        let options = run_options(&["a", "b"]);
        assert_eq!(options.mode, PromptMode::Default);
        assert_eq!(
            options.operands,
            vec![PathBuf::from("a"), PathBuf::from("b")]
        );
        assert_eq!(
            run_options(&["-f", "-i", "a"]).mode,
            PromptMode::Interactive
        );
        assert_eq!(run_options(&["-i", "-f", "a"]).mode, PromptMode::Force);
        assert_eq!(run_options(&["-rfv", "a"]).mode, PromptMode::Force);
        assert!(run_options(&["-ri", "a"]).recursive);
    }

    #[test]
    fn stops_option_parsing_at_double_dash() {
        let options = run_options(&["--", "-n", "b"]);
        assert_eq!(
            options.operands,
            vec![PathBuf::from("-n"), PathBuf::from("b")]
        );
    }

    #[test]
    fn parses_types_threads_and_filters() {
        let mut options = run_options(&["-t", "f,d", "a"]);
        assert_eq!(
            options.entry_types,
            vec![EntryType::File, EntryType::Directory]
        );
        assert!(run_options(&["-j4", "a"]).threads == 4);
        assert!(run_options(&["--threads=3", "a"]).threads == 3);

        options = run_options(&[
            "--older-than",
            "30d",
            "--newer-than=2026-01-01",
            "--size",
            "+10M",
            "--empty",
            "--one-file-system",
            "--no-preserve-root",
            "a",
        ]);
        assert_eq!(options.older_than.as_deref(), Some("30d"));
        assert_eq!(options.newer_than.as_deref(), Some("2026-01-01"));
        assert_eq!(options.size.as_deref(), Some("+10M"));
        assert!(options.empty);
        assert!(options.one_file_system);
        assert!(options.no_preserve_root);
    }

    #[test]
    fn rejects_bad_input() {
        assert!(parse_args(&[]).is_err());
        assert!(parse_args(&["-j0", "a"]).is_err());
        assert!(parse_args(&["--threads=999", "a"]).is_err());
        assert!(parse_args(&["-t", "x", "a"]).is_err());
        assert!(parse_args(&["--unknown", "a"]).is_err());
    }

    #[test]
    fn accepts_help_version_and_completions() {
        assert!(matches!(parse_args(&["--help"]).unwrap(), Invocation::Help));
        assert!(matches!(parse_args(&["-V"]).unwrap(), Invocation::Version));
        assert!(matches!(
            parse_args(&["--generate-completions", "bash"]).unwrap(),
            Invocation::Completions(CompletionShell::Bash)
        ));
        assert!(parse_args(&["--generate-completions", "powershell"]).is_err());
    }
}
