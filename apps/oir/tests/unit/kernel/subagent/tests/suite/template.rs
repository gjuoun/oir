mod suite {
    use super::super::tpl;
    use crate::kernel::subagent::{
        Context, Template, load_templates, lookup_template, parse_template,
    };
    use std::fs;
    use std::path::PathBuf;
    fn temp_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "oir-templates-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }
    fn tmpl_file(dir: &std::path::Path, name: &str, description: &str, body: &str) {
        fs::create_dir_all(dir).unwrap();
        let text = format!("---\ndescription: {description}\n---\n{body}");
        fs::write(dir.join(format!("{name}.md")), text).unwrap();
    }
    macro_rules! eq_cases {
        ($( $name:expr, $got:expr, $want:expr );+ $(;)?) => {
            $( assert_eq!($got, $want, "{}", $name); )+
        };
    }
    #[test]
    fn template_cases() {
        let mut finder = tpl("finder", "finds things", "You find things.\nBe thorough.");
        finder.model = Some("group/flash".to_owned());
        finder.effort = Some("low".to_owned());
        finder.context = Context::Fork;
        let finder_text = "---\ndescription: finds things\nmodel: group/flash\neffort: low\ncontext: fork\nbackground: false\nextra: ignored\n---\nYou find things.\nBe thorough.\n";
        let plain_text = "---\ndescription: \"quoted desc\"\n---\nBody only.\n";
        eq_cases! {
            "full frontmatter", parse_template("finder", finder_text).unwrap(), finder;
            "defaults and quotes", parse_template("plain", plain_text).unwrap(), tpl("plain", "quoted desc", "Body only.")
        }
        // tools list variants: bracketed, CSV, empty.
        let arr_text = "---\ndescription: d\ntools: [codemode, read, \"bash\", 'write']\n---\nbody";
        let csv_text = "---\ndescription: d\ntools: read, bash, mcp__slim__call\n---\nbody";
        let arr = parse_template("w", arr_text).unwrap();
        let csv = parse_template("c", csv_text).unwrap();
        let empty = parse_template("e", "---\ndescription: d\ntools: []\n---\nbody").unwrap();
        let want_arr = [
            "codemode".to_owned(),
            "read".to_owned(),
            "bash".to_owned(),
            "write".to_owned(),
        ];
        let want_csv = [
            "read".to_owned(),
            "bash".to_owned(),
            "mcp__slim__call".to_owned(),
        ];
        eq_cases! {
            "tools array", arr.tools.as_deref(), Some(want_arr.as_slice());
            "tools csv", csv.tools.as_deref(), Some(want_csv.as_slice());
            "tools empty", empty.tools.as_deref(), Some([].as_slice())
        }
        for (case, text, needle) in [
            ("no description", "---\nmodel: m\n---\nbody", "description"),
            ("no frontmatter", "just a body", "frontmatter"),
            (
                "bad context",
                "---\ndescription: d\ncontext: sideways\n---\nbody",
                "fresh or fork",
            ),
            (
                "unclosed",
                "---\ndescription: d\nbody without close",
                "not closed",
            ),
        ] {
            let err = parse_template("x", text).unwrap_err();
            assert!(err.contains(needle), "{case}: {err}");
        }
        let registry = vec![tpl("worker", "a user worker", "Worker body.")];
        let w = &registry[0];
        assert_eq!(w.name, "worker");
        assert_eq!(w.context, Context::Fresh);
        assert_eq!(w.tools, None);
        assert_eq!(w.prompt, "Worker body.");
        assert!(lookup_template(&registry, "worker").is_some());
        assert!(lookup_template(&registry, "general").is_none());
        assert!(lookup_template(&registry, "bogus").is_none());
        let __a = crate::kernel::subagent::default_templates();
        assert_eq!(__a, Vec::<Template>::new());
        let root = temp_root("worker-md");
        let project = root.join("project-agents");
        tmpl_file(&project, "worker", "file worker", "File worker body.\n");
        let templates = load_templates(None, &project);
        let found = lookup_template(&templates, "worker").expect("worker.md lookup");
        assert_eq!(found.name, "worker");
        assert_eq!(found.description, "file worker");
        assert_eq!(found.prompt, "File worker body.");
        let _ = fs::remove_dir_all(&root);
        let root = temp_root("load");
        let global = root.join("global-agents");
        let project = root.join("project-agents");
        tmpl_file(&global, "finder", "global finder", "Global body.\n");
        tmpl_file(&project, "finder", "project finder", "Project body.\n");
        tmpl_file(&project, "notes", "not a template body", "B\n");
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("broken.md"), "no frontmatter here\n").unwrap();
        let __a0 = project.join("ignore.txt");
        fs::write(__a0, "---\ndescription: nope\n---\nB\n").unwrap();
        let enabled = load_templates(Some(&global), &project);
        let names: Vec<&str> = enabled.iter().map(|t| t.name.as_str()).collect();
        for (name, present) in [("worker", false), ("notes", true), ("broken", false)] {
            assert_eq!(names.contains(&name), present, "{name}: {names:?}");
        }
        let finder = lookup_template(&enabled, "finder").expect("finder");
        let __m = "project template wins";
        assert_eq!(finder.description, "project finder", "{__m}");
        assert_eq!(finder.prompt, "Project body.");
        let empty = load_templates(None, &root.join("nowhere"));
        assert_eq!(empty, Vec::<Template>::new(), "no files, no templates");
        let _ = fs::remove_dir_all(&root);
    }
}
