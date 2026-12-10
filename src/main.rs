use spotui::ui::theme::RuntimeUiOptions;

fn main() {
    let mut arguments: Vec<String> = std::env::args().skip(1).collect();
    if arguments.first().is_some_and(|argument| argument == "--") {
        arguments.remove(0);
    }
    if arguments
        .iter()
        .any(|argument| argument == "--help" || argument == "-h")
    {
        print_help();
        return;
    }
    let options = match RuntimeUiOptions::from_args(&arguments) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(2);
        }
    };
    let code = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(spotui::app::run(options));
    std::process::exit(code);
}

fn print_help() {
    println!(
        "\
SpoTUI controls Spotify Connect from the terminal. It does not stream audio.

Usage: spotui [options]

Options:
      --no-animations
      --no-art
      --ascii
      --256-color
      --monochrome
      --theme <name>
      --theme-file <path>
  -h, --help

Environment:
  SPOTIFY_CLIENT_ID   Spotify application client id
"
    );
}
