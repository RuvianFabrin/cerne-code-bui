/// O ícone do `.exe`. Nos outros sistemas ele vai no pacote.
fn main() {
    println!("cargo:rerun-if-changed=empacotar/icone.ico");
    #[cfg(windows)]
    winresource::WindowsResource::new().set_icon("empacotar/icone.ico").compile().expect("pôr o ícone no programa");
}
