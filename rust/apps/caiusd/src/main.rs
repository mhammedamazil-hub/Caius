#![forbid(unsafe_code)]

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|a| a == "__sandbox") {
        std::process::exit(caius_sandbox::helper_main(args));
    }
    caiusd::run()
}
