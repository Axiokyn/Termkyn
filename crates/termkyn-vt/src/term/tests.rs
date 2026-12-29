use super::*;
use crate::cell::Underline;
use crate::select::{SelectMode, Selection};

fn term(cols: usize, rows: usize) -> Term {
    Term::new(cols, rows, 1000)
}

fn show(t: &Term) -> Vec<String> {
    (0..t.rows()).map(|y| t.text(t.grid.top() + y, 0, t.grid.top() + y, t.cols())).collect()
}

fn run(cols: usize, rows: usize, s: &str) -> Term {
    let mut t = term(cols, rows);
    t.feed(s.as_bytes());
    t
}

fn reply(t: &mut Term) -> String {
    String::from_utf8(std::mem::take(&mut t.reply)).unwrap().replace('\x1b', "^")
}

#[test]
fn writes_and_wraps() {
    let t = run(5, 3, "some words\r\nx");
    assert_eq!(show(&t), ["some", "words", "x"]);
    assert!(t.grid.row(0).wrapped && !t.grid.row(1).wrapped);
    assert_eq!(t.cursor(), (1, 2));
    // In the last column it waits for the letter that follows.
    let t = run(5, 3, "12345");
    assert_eq!(t.cursor(), (4, 0));
    let t = run(5, 3, "\x1b[?7l123456789");
    assert_eq!(show(&t)[0], "12349");
}

#[test]
fn scrollback_and_view() {
    let mut t = term(10, 3);
    for i in 0..10 {
        t.feed(format!("{i}\r\n").as_bytes());
    }
    assert_eq!(t.grid.history(), 8);
    assert_eq!(show(&t), ["8", "9", ""]);
    t.scroll_view(3);
    let top = t.view_top();
    assert_eq!(t.text(top, 0, top, 9), "5");
    // What keeps arriving does not move what is being looked at.
    t.feed(b"a\r\nb\r\n");
    assert_eq!(t.view_top(), top);
    t.set_history(2);
    assert_eq!((t.grid.history(), t.view), (2, 2));
    assert_eq!(t.text(t.view_top(), 0, t.view_top(), 9), "8");
}

#[test]
fn region_and_lines() {
    let mut t = run(5, 5, "1\r\n2\r\n3\r\n4\r\n5\x1b[2;4r\x1b[4;1H\n");
    assert_eq!(show(&t), ["1", "3", "4", "", "5"]);
    t.feed(b"\x1b[2;1H\x1bM");
    assert_eq!(show(&t), ["1", "", "3", "4", "5"]);
    t.feed(b"\x1b[3;1H\x1b[M");
    assert_eq!(show(&t), ["1", "", "4", "", "5"]);
    t.feed(b"\x1b[L");
    assert_eq!(show(&t), ["1", "", "", "4", "5"]);
    assert_eq!(t.grid.history(), 0);
}

#[test]
fn delete_insert_repeat() {
    let t = run(8, 2, "abcdef\x1b[1;3H\x1b[2P");
    assert_eq!(show(&t)[0], "abef");
    let t = run(8, 2, "abcdef\x1b[1;3H\x1b[2@");
    assert_eq!(show(&t)[0], "ab  cdef");
    let t = run(8, 2, "abcdef\x1b[1;3H\x1b[2X");
    assert_eq!(show(&t)[0], "ab  ef");
    let t = run(8, 2, "ab\x1b[3bc\x1b[1K");
    assert_eq!(show(&t)[0], "");
    let t = run(8, 2, "a\x1b[3b");
    assert_eq!(show(&t)[0], "aaaa");
    let t = run(8, 2, "\x1b[4habc\x1b[1;1Hx");
    assert_eq!(show(&t)[0], "xabc");
}

#[test]
fn widths() {
    let t = run(5, 3, "a漢字b");
    assert_eq!(show(&t), ["a漢字", "b", ""]);
    // A wide one that does not fit leaves the place empty and moves to the row below.
    let t = run(4, 3, "abc漢");
    assert_eq!(show(&t), ["abc", "漢", ""]);
    assert!(t.grid.row(0).at(3).attr.has(Attr::SKIP));
    assert_eq!(t.text(0, 0, 1, 4), "abc漢");
    // Overwriting half of it erases the rest.
    let t = run(5, 1, "漢\x1b[1;2Hx");
    assert_eq!(show(&t)[0], " x");
    let t = run(5, 1, "漢\x1b[1;1Hx");
    assert_eq!(show(&t)[0], "x");
    let t = run(5, 1, "e\u{301}z");
    assert_eq!(show(&t)[0], "e\u{301}z");
    assert_eq!(t.cursor(), (2, 0));
}

#[test]
fn clusters() {
    let fam = "👩\u{200d}💻";
    let t = run(10, 1, &format!("{fam}|"));
    assert_eq!(t.cursor().0, 5);
    let t = run(11, 1, &format!("\x1b[?2027h{fam}|🇦🇷|❤\u{fe0f}|👍🏽"));
    assert_eq!(show(&t)[0].trim_end(), format!("{fam}|🇦🇷|❤\u{fe0f}|👍🏽"));
    assert_eq!(t.cursor().0, 10, "pending on the last one");
    assert!(t.pending);
}

#[test]
fn styles() {
    let t = run(20, 1, "\x1b[1;3;4:3;38;2;1;2;3;48:5:9;58:2::7:8:9mx\x1b[0my");
    let (x, y) = (t.grid.row(0).at(0), t.grid.row(0).at(1));
    assert!(x.attr.has(Attr::BOLD) && x.attr.has(Attr::ITALIC));
    assert_eq!(x.attr.underline(), Underline::Curly);
    assert_eq!((x.fg, x.bg), (Color::rgb(1, 2, 3), Color::index(9)));
    assert_eq!(t.extras.get(x.extra).unwrap().underline, Color::rgb(7, 8, 9));
    assert_eq!((y.attr, y.fg, y.bg, y.extra), (Attr::default(), Color::DEFAULT, Color::DEFAULT, 0));
    // Erasing paints with the background in use.
    let t = run(4, 1, "\x1b[41m\x1b[K");
    assert_eq!(t.grid.row(0).at(3).bg, Color::index(1));
}

#[test]
fn alternate_screen() {
    let mut t = run(10, 3, "red\x1b[?1049h\x1b[2Jtan");
    assert_eq!(show(&t)[0], "tan");
    assert!(t.in_alt());
    t.resize(6, 4);
    t.feed(b"\x1b[?1049l!");
    assert_eq!(show(&t), ["red!", "", "", ""]);
    assert_eq!(t.grid.history(), 0);
}

#[test]
fn clearing_all_keeps_what_was_there() {
    let mut t = run(10, 3, "a\r\nb\x1b[H\x1b[2Jc");
    assert_eq!((t.grid.history(), show(&t)[0].as_str()), (2, "c"));
    t.feed(b"\x1b[3J");
    assert_eq!(t.grid.history(), 0);
}

#[test]
fn queries() {
    let mut t = term(80, 24);
    t.theme.bg = [0, 128, 255];
    t.feed(b"\x1b[c\x1b[5n\x1b[3;4H\x1b[6n\x1b[?2026$p\x1b[?9999$p\x1b[18t\x1b]11;?\x1b\\\x1bP$qm\x1b\\");
    assert_eq!(
        reply(&mut t),
        "^[?62;4;22;52c^[0n^[3;4R^[?2026;2$y^[?9999;0$y^[8;24;80t^]11;rgb:0000/8080/ffff^\\^P1$r0m^\\"
    );
    t.feed(b"\x1b[>1u\x1b[?u\x1b[=4;2u\x1b[?u\x1b[<u\x1b[?u\x1bP+q544e;5a5a\x1b\\\x1b[>0q");
    let r = reply(&mut t);
    assert!(r.starts_with("^[?1u^[?5u^[?0u^P1+r544e=787465726D2D323536636F6C6F72^\\^P0+r5a5a^\\^P>|Termkyn "), "{r}");
}

#[test]
fn title_colors_and_links() {
    let mut t = run(40, 2, "\x1b]2;Some\x07\x1b]4;1;#ff0000;2;rgb:00/ff/00\x1b\\\x1b]7;file://pc/tmp/a%20b\x07");
    assert_eq!((t.title.as_str(), t.cwd.as_str()), ("Some", "/tmp/a b"));
    assert_eq!(t.rgb(Color::index(1), true), [255, 0, 0]);
    assert_eq!(t.rgb(Color::index(2), true), [0, 255, 0]);
    t.feed(b"\x1b]8;;http://a.b/c\x1b\\here\x1b]8;;\x1b\\ no https://x.y/z(1). src/a.rs:3:");
    let l = |x| t.link_at((0, x)).map(|l| (l.target, l.start.1, l.end.1, l.url));
    assert_eq!(l(1), Some(("http://a.b/c".into(), 0, 4, true)));
    assert_eq!(l(5), None);
    assert_eq!(l(12), Some(("https://x.y/z(1)".into(), 8, 24, true)));
    assert_eq!(l(28), Some(("src/a.rs:3".into(), 26, 36, false)));
    assert_eq!(t.links_in(0, 1).len(), 2);
    t.feed(b"\x1b]104\x07\x1b]52;c;c29tZQ==\x07\x1b]52;c;?\x07");
    assert_ne!(t.rgb(Color::index(1), true), [255, 0, 0]);
    assert!(t.events.contains(&Event::Copy("some".into(), false)));
    assert!(t.reply.is_empty());
}

#[test]
fn marked_commands() {
    let mut t = term(20, 6);
    t.feed(b"\x1b]133;A\x07$ \x1b]133;B\x07ls -l\r\n\x1b]133;C\x07a\r\nb\r\n\x1b]133;D;2\x07");
    t.feed(b"\x1b]133;A\x07$ \x1b]133;B\x07true\r\n\x1b]133;C\x07\x1b]133;D;0\x07\x1b]133;A\x07$ \x1b]133;B\x07");
    let c: Vec<_> = t.commands.iter().map(|c| (c.text.as_str(), c.exit)).collect();
    assert_eq!(c, [("ls -l", Some(2)), ("true", Some(0))]);
    assert_eq!(t.command_output(1).unwrap(), "a\nb");
    assert_eq!(t.command_output(2).unwrap(), "");
    assert_eq!(t.command_at(2), Some(1));
    assert_eq!((t.prompt_near(4, true), t.prompt_near(0, false)), (Some(3), Some(3)));
    assert_eq!(t.shell, Shell::Input(2, 4));
    // Output with no end of line does not spoil the prompt that follows.
    t.feed(b"x\r\n\x1b]133;C\x07no end\x1b]133;D;0\x07\x1b]133;A\x07$ ");
    assert_eq!(show(&t)[3..], ["$ x", "no end", "$"]);
}

#[test]
fn reflows_on_a_width_change() {
    let mut t = run(10, 4, "0123456789abcde\r\nxy\r\n漢字漢字漢字");
    t.resize(5, 4);
    let all = |t: &Term| {
        let (a, b) = t.grid.span();
        t.text(a, 0, b - 1, t.cols()).trim_end().to_string()
    };
    assert_eq!(all(&t), "0123456789abcde\nxy\n漢字漢字漢字");
    assert_eq!(t.cursor(), (4, 3));
    t.resize(30, 4);
    assert_eq!(show(&t), ["0123456789abcde", "xy", "漢字漢字漢字", ""]);
    assert_eq!(t.cursor(), (12, 2));
    t.feed(b"!");
    assert_eq!(show(&t)[2], "漢字漢字漢字!");
}

/// When the width changes with the prompt in view, the one that redraws it is the shell.
#[test]
fn the_prompt_is_redrawn() {
    let mut t = term(20, 5);
    t.feed(b"output\r\n\x1b]133;A\x07someone@laptop $ \x1b]133;B\x07one long command");
    assert_eq!(t.cursor(), (13, 2));
    t.resize(40, 5);
    // Until the shell writes, the old one stays in view: otherwise it blinks.
    let old = ["output", "someone@laptop $ one", " long command", "", ""];
    assert_eq!(show(&t), old);
    t.feed(b"");
    assert_eq!((show(&t), t.cursor()), (old.map(String::from).to_vec(), (13, 2)));
    // The shell goes up the rows it took and writes again.
    t.feed(b"\r");
    assert_eq!(show(&t), ["output", "", "", "", ""]);
    t.feed(b"\r\x1b[A\x1b[J\x1b]133;A\x07someone@laptop $ \x1b]133;B\x07one long command");
    assert_eq!(show(&t)[..2], ["output", "someone@laptop $ one long command"]);
    assert_eq!(t.shell, Shell::Input(17, 1));
}

/// Dragging the border sends many sizes before the shell gets to write.
#[test]
fn the_prompt_is_redrawn_after_several_sizes() {
    let start = b"output that is long\r\n\x1b]133;A\x07me $ \x1b]133;B\x07ls \xe4\xb8\xad\xe6\x96\x87 file";
    for sizes in [&[(30, 6), (40, 6)][..], &[(12, 6), (9, 4), (33, 7)], &[(24, 3), (24, 6)], &[(7, 6), (8, 2)]] {
        let mut t = term(20, 6);
        t.feed(start);
        for &(cols, rows) in sizes {
            t.resize(cols, rows);
            let (_, y) = t.cursor();
            assert!(show(&t)[y].starts_with("me $ ls"), "{sizes:?}: {:?}", show(&t));
            assert_eq!(t.shell, Shell::Input(5, t.view_top() + y));
        }
        t.feed(b"\r\x1b[K");
        let (_, y) = t.cursor();
        assert!(show(&t)[y..].iter().all(String::is_empty), "{sizes:?}: {:?}", show(&t));
        let all: String = t.all_text().split_whitespace().collect();
        assert_eq!(all, "outputthatislong", "{sizes:?}");
    }
}

#[test]
fn height_change() {
    let mut t = term(10, 4);
    (0..8).for_each(|i| t.feed(format!("{i}\r\n").as_bytes()));
    t.resize(10, 2);
    assert_eq!(show(&t), ["7", ""]);
    t.resize(10, 6);
    assert_eq!(show(&t), ["3", "4", "5", "6", "7", ""]);
    // After clearing, enlarging does not move the prompt down.
    let mut t = run(10, 4, "a\r\nb\r\nc\x1b[H\x1b[2J$");
    t.resize(10, 8);
    assert_eq!((show(&t)[0].as_str(), t.cursor()), ("$", (1, 0)));
}

#[test]
fn select_and_find() {
    let t = run(12, 4, "ls /usr/bin: some\r\nMore Élite");
    let w = |l, x| Selection::new(&t, SelectMode::Word, (l, x)).text(&t);
    assert_eq!((w(0, 5), w(0, 1), w(1, 2)), ("/usr/bin".into(), "ls".into(), "some".into()));
    assert_eq!(Selection::new(&t, SelectMode::Line, (1, 0)).text(&t), "ls /usr/bin: some");
    let mut s = Selection::new(&t, SelectMode::Char, (2, 4));
    s.extend(&t, (0, 3));
    assert_eq!(s.text(&t), "/usr/bin: some\nMore");
    assert_eq!((s.columns(0, 12), s.columns(1, 12), s.columns(3, 12)), (Some((3, 12)), Some((0, 12)), None));
    let mut s = Selection::new(&t, SelectMode::Block, (0, 0));
    s.extend(&t, (2, 2));
    assert_eq!(s.text(&t), "ls\n s\nMo");
    assert!(s.still_valid(&t));
    assert_eq!(t.find("élite", 10), [((2, 5), (2, 10))]);
    assert_eq!(t.find("ÉLITE", 10), []);
    assert_eq!(t.find("bin: so", 10), [((0, 8), (1, 3))]);
    assert_eq!(t.find("e", 10).len(), 3);
}

#[test]
fn images() {
    let mut t = run(20, 5, "");
    t.cell_px = (10, 20);
    // 25×30 px: 3 columns and 2 rows.
    t.feed(format!("\x1b_Ga=T,f=24,s=25,v=30,i=7;{}\x1b\\", image::to_base64(&vec![9; 25 * 30 * 3])).as_bytes());
    assert_eq!(reply(&mut t), "^_Gi=7;OK^\\");
    let im = t.grid.row(0).images.as_ref().unwrap();
    assert_eq!((im[0].cols, im[0].rows, im[0].image.w), (3, 2, 25));
    assert_eq!(t.cursor(), (3, 1));
    // With a larger font, the image grows too: it keeps taking the same cells.
    assert!(t.set_cell_px((20, 40)) && !t.set_cell_px((20, 40)));
    let px = |t: &Term| t.grid.row(0).images.as_ref().unwrap()[0].px;
    assert_eq!(px(&t), (50, 60));
    t.set_cell_px((10, 20));
    assert_eq!(px(&t), (25, 30));
    t.feed(b"\x1b_Ga=p,i=7,c=2,r=1,q=2\x1b\\\x1b_Ga=p,i=9\x1b\\");
    assert_eq!(reply(&mut t), "^_Gi=9;ENOENT:no image^\\");
    t.feed(b"\x1b_Ga=d\x1b\\");
    assert!((0..5).all(|y| t.grid.row(y).images.is_none()));
    // Sixel taller than the screen: it scrolls what came before into the history.
    t.feed(format!("\x1b[5;1H\x1bPq#1{}\x1b\\z", "~-".repeat(10)).as_bytes());
    assert_eq!(t.grid.history(), 2);
    assert_eq!(show(&t)[4], "z");
    let (l, _) = t.grid.heads().find(|(_, r)| !r.images.is_empty()).unwrap();
    assert_eq!(l, 4);
}

/// A text could name a file that never ends (`/proc/self/pagemap`) and take all the memory.
#[test]
fn an_image_is_not_read_from_the_system() {
    let ask = |path: &str| {
        let mut t = run(20, 5, "");
        t.feed(format!("\x1b_Ga=T,t=f,f=32,s=1,v=1,i=3;{}\x1b\\", image::to_base64(path.as_bytes())).as_bytes());
        reply(&mut t)
    };
    for path in ["/proc/self/status", "/proc/self/../self/status", "/sys/kernel/uevent_seqnum", "/dev/null"] {
        assert_eq!(ask(path), "^_Gi=3;EINVAL:bad file^\\", "{path}");
    }
    let own = std::env::temp_dir().join(format!("termkyn-image-{}", std::process::id()));
    std::fs::write(&own, [9; 4]).unwrap();
    assert_eq!(ask(&own.to_string_lossy()), "^_Gi=3;OK^\\");
    std::fs::remove_file(&own).unwrap();
}

/// The images in the scrollback have a limit too: the oldest leave, the newest stays.
#[test]
fn images_do_not_fill_the_memory() {
    let mut t = run(20, 5, "");
    t.image_room = 100_000;
    // Of 100×100 px, solid: 40 KB each.
    let left = |t: &Term| t.grid.heads().map(|(_, r)| r.images.len()).sum::<usize>();
    for _ in 0..50 {
        t.feed(b"\x1bPq\"1;1;100;100#1~\x1b\\\r\n");
        assert!((1..=2).contains(&left(&t)), "{}", left(&t));
    }
    // The same one many times takes up the memory of one.
    t.feed(b"\x1b[H\x1b[2J\x1b[3J");
    let data = image::to_base64(&[9; 100 * 100 * 3]);
    t.feed(format!("\x1b_Ga=t,q=2,f=24,s=100,v=100,i=7;{data}\x1b\\").as_bytes());
    for _ in 0..50 {
        t.feed(b"\x1b_Ga=p,q=2,i=7\x1b\\\r\n");
    }
    assert_eq!(left(&t), 50);
}

/// An image of our own goes under the text, can have its drawing changed, leaves with its row.
#[test]
fn own_image() {
    let mut t = run(20, 5, "red\r\ntan\r\n");
    let im = |v: u8| std::rc::Rc::new(image::Image::new(1, 1, vec![v; 4]));
    let first = |p: &Placement| p.image.row(0, &mut Vec::new())[0];
    let k = t.underlay(im(1), (0, 0), (10, 2));
    assert_eq!((t.cursor(), show(&t)[1].as_str(), t.image_line(k, 0..100)), ((0, 2), "tan", Some(0)));
    t.feed(b"a\r\nb\r\nc\r\nd\r\n");
    assert!(t.repaint(k, im(2), (10, 2)) && t.grid.history() > 0, "it is still in the scrollback");
    assert_eq!(first(&t.grid.head(0).unwrap().images[0]), 2);
    // On the other screen (vim's), it is still there underneath.
    t.feed(b"\x1b[?1049h");
    assert!(t.repaint(k, im(3), (9, 2)) && t.image_line(k, 0..100).is_none());
    t.feed(b"\x1b[?1049l");
    let p = &t.grid.head(0).unwrap().images[0];
    assert_eq!((first(p), p.cols, p.rows), (3, 9, 2));
    t.feed(b"\x1b[H\x1b[2J\x1b[3J");
    assert!(!t.repaint(k, im(2), (10, 2)), "it went away when clearing");
}

fn dice(mut seed: u64) -> impl FnMut() -> u64 {
    move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    }
}

/// What arrives split anywhere (that is how the system delivers it) gives the same as whole.
#[test]
fn split_input_gives_the_same() {
    let bits = [
        "some words ",
        "漢字",
        "e\u{301}",
        "👩\u{200d}💻",
        "\u{1f1e6}\u{1f1f7}",
        "\r\n",
        "\t",
        "\x08",
        "\x1b[1;38;5;200m",
        "\x1b[38:2::9:8:7m",
        "\x1b[4:3m",
        "\x1b[0m",
        "\x1b[3;4H",
        "\x1b[2K",
        "\x1b[J",
        "\x1b[2;5r",
        "\x1b[r",
        "\x1bM",
        "\x1b[2L",
        "\x1b[3P",
        "\x1b[2@",
        "\x1b]0;title ñ\x07",
        "\x1b]2;other\x1b\\",
        "\x1b]8;;https://a.b/ñ\x07x\x1b]8;;\x07",
        "\x1b]133;A\x07$ \x1b]133;B\x07",
        "\x1b]133;C\x07",
        "\x1b[?1049h",
        "\x1b[?1049l",
        "\x1b[6n",
        "\x1b[c",
        "\x1bP$qm\x1b\\",
        "\x1b[?2027h",
        "\x1b[5b",
        "\x1b[?7l",
        "\x1b[?7h",
        "\x1b(0qqx\x1b(B",
        "\x1b]9;4;1;30\x07",
        "\x1b[>1u",
        "\x1b[<u",
    ];
    for seed in 1..=120u64 {
        let mut rnd = dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let all: Vec<u8> = (0..160).flat_map(|_| bits[(rnd() % bits.len() as u64) as usize].bytes()).collect();
        let (mut whole, mut parts) = (term(23, 9), term(23, 9));
        whole.feed(&all);
        let mut rest = &all[..];
        while !rest.is_empty() {
            let n = (1 + rnd() as usize % if rnd() % 3 == 0 { 40 } else { 3 }).min(rest.len());
            parts.feed(&rest[..n]);
            rest = &rest[n..];
        }
        assert_eq!(whole.all_text(), parts.all_text(), "seed {seed}");
        assert_eq!(show(&whole), show(&parts), "seed {seed}");
        assert_eq!((whole.cursor(), &whole.title), (parts.cursor(), &parts.title), "seed {seed}");
        assert_eq!(whole.reply, parts.reply, "seed {seed}");
        assert_eq!(whole.events.len(), parts.events.len(), "seed {seed}");
        for y in 0..whole.rows() {
            let same = |a: &Cell, b: &Cell| (a.fg, a.bg, a.attr) == (b.fg, b.bg, b.attr);
            let (a, b) = (whole.grid.row(y), parts.grid.row(y));
            assert!(a.cells.iter().zip(&b.cells).all(|(a, b)| same(a, b)), "seed {seed}, row {y}");
        }
    }
}

/// Shrinking and enlarging the window, however many times, does not lose a single letter.
#[test]
fn width_round_trip() {
    let words = ["some ", "漢字", "e\u{301}", "👩\u{200d}💻 ", "long-long-longish ", "  ", "x"];
    for seed in 1..=200u64 {
        let mut rnd = dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut t = term(40, 10);
        t.feed(b"\x1b[?2027h");
        for i in 0..rnd() % 25 {
            let n = rnd() % 14;
            let line: String = (0..n).map(|_| words[(rnd() % words.len() as u64) as usize]).collect();
            t.feed(format!("{i}{line}.\r\n").as_bytes());
        }
        let want = t.all_text();
        let mut sizes = Vec::new();
        for _ in 0..1 + rnd() % 6 {
            let size = (2 + (rnd() % 90) as usize, 1 + (rnd() % 30) as usize);
            sizes.push(size);
            t.resize(size.0, size.1);
            assert_eq!(t.all_text().trim_end(), want.trim_end(), "seed {seed}: {sizes:?}");
        }
        t.resize(40, 10);
        assert_eq!(t.all_text().trim_end(), want.trim_end(), "seed {seed}: {sizes:?} and back");
        // Each line with its mark: it is what the window looks at to know what to redraw.
        let mut marks: Vec<u64> = t.grid.heads().map(|(_, r)| r.seq).collect();
        marks.sort_unstable();
        assert!(marks[0] > 0 && marks.windows(2).all(|w| w[0] < w[1]), "seed {seed}: {sizes:?}, {marks:?}");
        assert_eq!(t.cursor().0, 0, "seed {seed}: {sizes:?}");
    }
}

/// Whatever arrives, the screen stays whole and does not crash.
#[test]
fn garbage() {
    let mut rnd = dice(0x1234_5678_9abc_def0);
    let bits: Vec<&[u8]> = vec![
        b"\x1b[",
        b"\x1b]",
        b"\x1bP",
        b"\x1b_G",
        b"\x1b\\",
        b"\x07",
        b";",
        b":",
        b"?",
        b">",
        b"H",
        b"J",
        b"K",
        b"m",
        b"r",
        b"L",
        b"M",
        b"P",
        b"@",
        b"S",
        b"T",
        b"h",
        b"l",
        b"u",
        b"1",
        b"2",
        b"38",
        b"1049",
        b"2027",
        b"6",
        b"7",
        b"133;A\x07",
        b"133;B\x07",
        b"133;C\x07",
        b"133;D;1\x07",
        "漢".as_bytes(),
        "é\u{301}".as_bytes(),
        "👩\u{200d}💻".as_bytes(),
        b"\r\n",
        b"\n",
        b"\t",
        b"\x08",
        b"some ",
        b"\x1bM",
        b"\x1bD",
        b"\x1b7",
        b"\x1b8",
        b"\x1bc",
        b"\xff",
        b"a=T,f=32,s=1,v=1;AAAAAA==",
        b"q\"1;1;9;9#1~~-",
        b"\x1b[?2027h",
        b"99999",
        b"b",
        b"X",
    ];
    let mut t = term(13, 7);
    for round in 0..60_000 {
        let b = bits[(rnd() % bits.len() as u64) as usize];
        t.feed(b);
        if round % 37 == 0 {
            t.resize(1 + (rnd() % 30) as usize, 1 + (rnd() % 12) as usize);
        }
        if round % 11 == 0 {
            t.scroll_view((rnd() % 9) as isize - 4);
        }
        let (x, y) = t.cursor();
        assert!(x < t.cols() && y < t.rows());
        for y in 0..t.rows() {
            let r = t.grid.row(y);
            assert_eq!(r.cells.len(), t.cols());
            for (x, c) in r.cells.iter().enumerate() {
                if c.attr.has(Attr::SPACER) {
                    assert!(x > 0 && r.cells[x - 1].attr.has(Attr::WIDE), "a stray half letter, round {round}");
                }
                if c.attr.has(Attr::WIDE) {
                    assert!(r.at(x + 1).attr.has(Attr::SPACER), "wide without its other half, round {round}");
                }
            }
        }
        if round % 501 == 0 {
            t.find("ho", 100);
            let (a, b) = t.grid.span();
            t.links_in(a, b);
            Selection::new(&t, SelectMode::Word, (b - 1, 3)).text(&t);
            t.command_output(3);
            t.all_text();
        }
        t.events.clear();
        t.reply.clear();
    }
}

#[test]
fn a_multiline_command_survives_a_resize() {
    let mut t = Term::new(30, 8, 100);
    t.feed(b"\x1b]133;A;redraw=last\x07$ \x1b]133;B\x07echo \"red\r\n\x1b]133;P;k=s\x07> tan");
    t.resize(40, 8);
    assert_eq!(t.all_text().trim_end(), "$ echo \"red\n> tan");
    // The shell redraws only the bottom row.
    t.feed(b"\r");
    assert_eq!(t.all_text().trim_end(), "$ echo \"red");
}

#[test]
fn what_is_typed_so_far() {
    let mut t = Term::new(30, 4, 100);
    assert_eq!(t.typing(), None);
    t.feed(b"\x1b]133;A\x07$ \x1b]133;B\x07");
    assert_eq!(t.typing(), Some((String::new(), 28)));
    t.feed(b"git st");
    assert_eq!(t.typing(), Some(("git st".into(), 22)));
    // The trailing space counts, and in the middle of what is typed there is no suggestion.
    t.feed(b" ");
    assert_eq!(t.typing(), Some(("git st ".into(), 21)));
    t.feed(b"\x1b[4D");
    assert_eq!(t.typing(), None);
    // The time on the right belongs to the prompt.
    t.feed(b"\r\x1b[2C\x1b[Kls\x1b7\x1b[25G12:30\x1b8");
    assert_eq!(t.typing(), Some(("ls".into(), 18)));
    t.feed(b"\x1b[14C");
    assert_eq!(t.typing(), None);
    // One that goes on in another row because of the width is the same one; with “>”, it is not.
    t.feed(b"\r\x1b[2C\x1b[Kecho abcdefghijklmnopqrstuvwxyz");
    assert_eq!(t.typing(), Some(("echo abcdefghijklmnopqrstuvwxyz".into(), 27)));
    t.feed(b"\r\n\x1b]133;P;k=s\x07> si");
    assert_eq!(t.typing(), None);
    // Nor while a command is running. And with a leading space the command is private.
    let mut t = Term::new(30, 4, 100);
    t.feed(b"\x1b]133;A\x07$ \x1b]133;B\x07 token\r\n\x1b]133;C\x07");
    assert_eq!(t.typing(), None);
    assert_eq!(t.command(1).map(|c| (c.text.as_str(), c.private)), Some(("token", true)));
    t.feed(b"\x1b]133;D;0\x07\x1b]133;A\x07$ \x1b]133;B\x07ls\r\n\x1b]133;C\x07");
    assert_eq!(t.command(2).map(|c| c.private), Some(false));
}
