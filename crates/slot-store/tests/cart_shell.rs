use slot_store::{Outline, ShellChoice, ShellFinish};

#[test]
fn a_choice_reads_back_as_itself() {
    for outline in [Outline::Auto, Outline::Notched, Outline::Rounded, Outline::Psx] {
        for finish in [ShellFinish::Solid, ShellFinish::Clear, ShellFinish::Glitter, ShellFinish::SolidGlitter, ShellFinish::ClearGlitter] {
            for colour in [[0, 0, 0], [0xff, 0xff, 0xff], [0x86, 0xb9, 0xbf]] {
                let c = ShellChoice {
                    outline,
                    colour,
                    finish,
                };
                assert_eq!(ShellChoice::parse(&c.to_value()), Some(c));
            }
        }
    }
    assert_eq!(
        ShellChoice::parse("rounded 86B9BF glitter")
            .unwrap()
            .to_value(),
        "rounded 86b9bf glitter"
    );
}

#[test]
fn anything_else_is_no_choice() {
    for bad in [
        "",
        "auto",
        "auto 86b9bf",
        "auto 86b9bf solid extra",
        "square 86b9bf solid",
        "auto 86b9b solid",
        "auto 86b9bg solid",
        "auto 86b9bf matte",
        "Auto 86b9bf solid",
    ] {
        assert_eq!(ShellChoice::parse(bad), None, "{bad:?}");
    }
}
