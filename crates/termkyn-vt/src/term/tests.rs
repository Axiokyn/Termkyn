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
fn escribe_y_corta() {
    let t = run(5, 3, "hola mundo\r\nx");
    assert_eq!(show(&t), ["hola", "mundo", "x"]);
    assert!(t.grid.row(0).wrapped && !t.grid.row(1).wrapped);
    assert_eq!(t.cursor(), (1, 2));
    // En la última columna espera a la letra que sigue.
    let t = run(5, 3, "12345");
    assert_eq!(t.cursor(), (4, 0));
    let t = run(5, 3, "\x1b[?7l123456789");
    assert_eq!(show(&t)[0], "12349");
}

#[test]
fn historial_y_vista() {
    let mut t = term(10, 3);
    for i in 0..10 {
        t.feed(format!("{i}\r\n").as_bytes());
    }
    assert_eq!(t.grid.history(), 8);
    assert_eq!(show(&t), ["8", "9", ""]);
    t.scroll_view(3);
    let top = t.view_top();
    assert_eq!(t.text(top, 0, top, 9), "5");
    // Lo que sigue llegando no mueve lo que se mira.
    t.feed(b"a\r\nb\r\n");
    assert_eq!(t.view_top(), top);
    t.set_history(2);
    assert_eq!((t.grid.history(), t.view), (2, 2));
    assert_eq!(t.text(t.view_top(), 0, t.view_top(), 9), "8");
}

#[test]
fn region_y_lineas() {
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
fn borrar_insertar_repetir() {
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
fn anchos() {
    let t = run(5, 3, "a漢字b");
    assert_eq!(show(&t), ["a漢字", "b", ""]);
    // Un ancho que no entra deja el lugar vacío y pasa abajo.
    let t = run(4, 3, "abc漢");
    assert_eq!(show(&t), ["abc", "漢", ""]);
    assert!(t.grid.row(0).at(3).attr.has(Attr::SKIP));
    assert_eq!(t.text(0, 0, 1, 4), "abc漢");
    // Pisar la mitad borra el resto.
    let t = run(5, 1, "漢\x1b[1;2Hx");
    assert_eq!(show(&t)[0], " x");
    let t = run(5, 1, "漢\x1b[1;1Hx");
    assert_eq!(show(&t)[0], "x");
    let t = run(5, 1, "e\u{301}z");
    assert_eq!(show(&t)[0], "e\u{301}z");
    assert_eq!(t.cursor(), (2, 0));
}

#[test]
fn grupos() {
    let fam = "👩\u{200d}💻";
    let t = run(10, 1, &format!("{fam}|"));
    assert_eq!(t.cursor().0, 5);
    let t = run(11, 1, &format!("\x1b[?2027h{fam}|🇦🇷|❤\u{fe0f}|👍🏽"));
    assert_eq!(show(&t)[0].trim_end(), format!("{fam}|🇦🇷|❤\u{fe0f}|👍🏽"));
    assert_eq!(t.cursor().0, 10, "pendiente en la última");
    assert!(t.pending);
}

#[test]
fn estilos() {
    let t = run(20, 1, "\x1b[1;3;4:3;38;2;1;2;3;48:5:9;58:2::7:8:9mx\x1b[0my");
    let (x, y) = (t.grid.row(0).at(0), t.grid.row(0).at(1));
    assert!(x.attr.has(Attr::BOLD) && x.attr.has(Attr::ITALIC));
    assert_eq!(x.attr.underline(), Underline::Curly);
    assert_eq!((x.fg, x.bg), (Color::rgb(1, 2, 3), Color::index(9)));
    assert_eq!(t.extras.get(x.extra).unwrap().underline, Color::rgb(7, 8, 9));
    assert_eq!((y.attr, y.fg, y.bg, y.extra), (Attr::default(), Color::DEFAULT, Color::DEFAULT, 0));
    // Borrar pinta con el fondo en uso.
    let t = run(4, 1, "\x1b[41m\x1b[K");
    assert_eq!(t.grid.row(0).at(3).bg, Color::index(1));
}

#[test]
fn pantalla_alternativa() {
    let mut t = run(10, 3, "uno\x1b[?1049h\x1b[2Jdos");
    assert_eq!(show(&t)[0], "dos");
    assert!(t.in_alt());
    t.resize(6, 4);
    t.feed(b"\x1b[?1049l!");
    assert_eq!(show(&t), ["uno!", "", "", ""]);
    assert_eq!(t.grid.history(), 0);
}

#[test]
fn borrar_todo_guarda_lo_que_habia() {
    let mut t = run(10, 3, "a\r\nb\x1b[H\x1b[2Jc");
    assert_eq!((t.grid.history(), show(&t)[0].as_str()), (2, "c"));
    t.feed(b"\x1b[3J");
    assert_eq!(t.grid.history(), 0);
}

#[test]
fn preguntas() {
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
fn titulo_colores_y_enlaces() {
    let mut t = run(40, 2, "\x1b]2;Hola\x07\x1b]4;1;#ff0000;2;rgb:00/ff/00\x1b\\\x1b]7;file://pc/tmp/a%20b\x07");
    assert_eq!((t.title.as_str(), t.cwd.as_str()), ("Hola", "/tmp/a b"));
    assert_eq!(t.rgb(Color::index(1), true), [255, 0, 0]);
    assert_eq!(t.rgb(Color::index(2), true), [0, 255, 0]);
    t.feed(b"\x1b]8;;http://a.b/c\x1b\\aqui\x1b]8;;\x1b\\ no https://x.y/z(1). src/a.rs:3:");
    let l = |x| t.link_at((0, x)).map(|l| (l.target, l.start.1, l.end.1, l.url));
    assert_eq!(l(1), Some(("http://a.b/c".into(), 0, 4, true)));
    assert_eq!(l(5), None);
    assert_eq!(l(12), Some(("https://x.y/z(1)".into(), 8, 24, true)));
    assert_eq!(l(28), Some(("src/a.rs:3".into(), 26, 36, false)));
    assert_eq!(t.links_in(0, 1).len(), 2);
    t.feed(b"\x1b]104\x07\x1b]52;c;aG9sYQ==\x07\x1b]52;c;?\x07");
    assert_ne!(t.rgb(Color::index(1), true), [255, 0, 0]);
    assert!(t.events.contains(&Event::Copy("hola".into(), false)));
    assert!(t.reply.is_empty());
}

#[test]
fn comandos_marcados() {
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
    // Una salida sin fin de línea no arruina el aviso que sigue.
    t.feed(b"x\r\n\x1b]133;C\x07sin fin\x1b]133;D;0\x07\x1b]133;A\x07$ ");
    assert_eq!(show(&t)[3..], ["$ x", "sin fin", "$"]);
}

#[test]
fn reacomoda_al_cambiar_el_ancho() {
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

/// Al cambiar el ancho con el aviso a la vista, quien lo dibuja de nuevo es el intérprete.
#[test]
fn el_aviso_se_dibuja_de_nuevo() {
    let mut t = term(20, 5);
    t.feed(b"salida\r\n\x1b]133;A\x07usuario@equipo $ \x1b]133;B\x07un comando largo");
    assert_eq!(t.cursor(), (13, 2));
    t.resize(40, 5);
    assert_eq!(show(&t), ["salida", "", "", "", ""]);
    // El intérprete sube los renglones que ocupaba y vuelve a escribir.
    assert_eq!(t.cursor(), (13, 2));
    t.feed(b"\r\x1b[A\x1b[J\x1b]133;A\x07usuario@equipo $ \x1b]133;B\x07un comando largo");
    assert_eq!(show(&t)[..2], ["salida", "usuario@equipo $ un comando largo"]);
    assert_eq!(t.shell, Shell::Input(17, 1));
}

#[test]
fn alto() {
    let mut t = term(10, 4);
    (0..8).for_each(|i| t.feed(format!("{i}\r\n").as_bytes()));
    t.resize(10, 2);
    assert_eq!(show(&t), ["7", ""]);
    t.resize(10, 6);
    assert_eq!(show(&t), ["3", "4", "5", "6", "7", ""]);
    // Después de limpiar, agrandar no baja el aviso.
    let mut t = run(10, 4, "a\r\nb\r\nc\x1b[H\x1b[2J$");
    t.resize(10, 8);
    assert_eq!((show(&t)[0].as_str(), t.cursor()), ("$", (1, 0)));
}

#[test]
fn seleccionar_y_buscar() {
    let t = run(12, 4, "ls /usr/bin: hola\r\nOtra Línea");
    let w = |l, x| Selection::new(&t, SelectMode::Word, (l, x)).text(&t);
    assert_eq!((w(0, 5), w(0, 1), w(1, 2)), ("/usr/bin".into(), "ls".into(), "hola".into()));
    assert_eq!(Selection::new(&t, SelectMode::Line, (1, 0)).text(&t), "ls /usr/bin: hola");
    let mut s = Selection::new(&t, SelectMode::Char, (2, 4));
    s.extend(&t, (0, 3));
    assert_eq!(s.text(&t), "/usr/bin: hola\nOtra");
    assert_eq!((s.columns(0, 12), s.columns(1, 12), s.columns(3, 12)), (Some((3, 12)), Some((0, 12)), None));
    let mut s = Selection::new(&t, SelectMode::Block, (0, 0));
    s.extend(&t, (2, 2));
    assert_eq!(s.text(&t), "ls\n h\nOt");
    assert!(s.still_valid(&t));
    assert_eq!(t.find("línea", 10), [((2, 5), (2, 10))]);
    assert_eq!(t.find("LÍNEA", 10), []);
    assert_eq!(t.find("bin: ho", 10), [((0, 8), (1, 3))]);
    assert_eq!(t.find("a", 10).len(), 3);
}

#[test]
fn imagenes() {
    let mut t = run(20, 5, "");
    t.cell_px = (10, 20);
    // 25×30 px: 3 columnas y 2 renglones.
    t.feed(format!("\x1b_Ga=T,f=24,s=25,v=30,i=7;{}\x1b\\", image::to_base64(&vec![9; 25 * 30 * 3])).as_bytes());
    assert_eq!(reply(&mut t), "^_Gi=7;OK^\\");
    let im = t.grid.row(0).images.as_ref().unwrap();
    assert_eq!((im[0].cols, im[0].rows, im[0].image.w), (3, 2, 25));
    assert_eq!(t.cursor(), (3, 1));
    // Con la letra más grande, la imagen también: sigue ocupando las mismas celdas.
    assert!(t.set_cell_px((20, 40)) && !t.set_cell_px((20, 40)));
    let px = |t: &Term| t.grid.row(0).images.as_ref().unwrap()[0].px;
    assert_eq!(px(&t), (50, 60));
    t.set_cell_px((10, 20));
    assert_eq!(px(&t), (25, 30));
    t.feed(b"\x1b_Ga=p,i=7,c=2,r=1,q=2\x1b\\\x1b_Ga=p,i=9\x1b\\");
    assert_eq!(reply(&mut t), "^_Gi=9;ENOENT:no image^\\");
    t.feed(b"\x1b_Ga=d\x1b\\");
    assert!((0..5).all(|y| t.grid.row(y).images.is_none()));
    // Sixel más alto que la pantalla: corre lo anterior al historial.
    t.feed(format!("\x1b[5;1H\x1bPq#1{}\x1b\\z", "~-".repeat(10)).as_bytes());
    assert_eq!(t.grid.history(), 2);
    assert_eq!(show(&t)[4], "z");
    let (l, _) = t.grid.lines().find(|(_, r)| r.images.is_some()).unwrap();
    assert_eq!(l, 4);
}

/// Con cualquier cosa que llegue, la pantalla queda entera y no se cae.
#[test]
fn basura() {
    let mut seed = 0x1234_5678_9abc_def0u64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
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
        b"hola ",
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
                    assert!(x > 0 && r.cells[x - 1].attr.has(Attr::WIDE), "media letra suelta, vuelta {round}");
                }
                if c.attr.has(Attr::WIDE) {
                    assert!(r.at(x + 1).attr.has(Attr::SPACER), "ancho sin su otra mitad, vuelta {round}");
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
fn un_comando_de_varias_lineas_no_se_borra_al_estirar() {
    let mut t = Term::new(30, 8, 100);
    t.feed(b"\x1b]133;A;redraw=last\x07$ \x1b]133;B\x07echo \"uno\r\n\x1b]133;P;k=s\x07> dos");
    t.resize(40, 8);
    // El interprete vuelve a dibujar solo el renglon de abajo.
    assert_eq!(t.all_text().trim_end(), "$ echo \"uno");
}
