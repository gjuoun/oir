mod suite {
    use std::fs;
    use std::path::PathBuf;

    use crate::kernel::subagent::{
        Context, Template, load_templates, lookup_template, parse_template,
    };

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

    fn write_template(dir: &std::path::Path, name: &str, body: &str) {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join(format!("{name}.md")), body).unwrap();
    }

    #[test]
    fn template_parse_frontmatter_and_body() {
        let text = "---\ndescription: finds things\nmodel: group/flash\neffort: low\ncontext: fork\nbackground: false\nextra: ignored\n---\nYou find things.\nBe thorough.\n";
        let t = parse_template("finder", text).unwrap();
        assert_eq!(t.name, "finder");
        assert_eq!(t.description, "finds things");
        assert_eq!(t.model.as_deref(), Some("group/flash"));
        assert_eq!(t.effort.as_deref(), Some("low"));
        assert_eq!(t.context, Context::Fork);
        assert_eq!(t.name, "finder");
        assert_eq!(t.prompt, "You find things.\nBe thorough.");
    }

    #[test]
    fn template_parse_defaults_and_quotes() {
        let text = "---\ndescription: \"quoted desc\"\n---\nBody only.\n";
        let t = parse_template("plain", text).unwrap();
        assert_eq!(t.description, "quoted desc");
        assert_eq!(t.model, None);
        assert_eq!(t.effort, None);
        assert_eq!(t.context, Context::Fresh);
        assert_eq!(t.tools, None);
        assert_eq!(t.prompt, "Body only.");
    }

    #[test]
    fn template_parse_tools_list_variants() {
        let arr = "---\ndescription: d\ntools: [codemode, read, \"bash\", 'write']\n---\nbody";
        let t = parse_template("w", arr).unwrap();
        assert_eq!(
            t.tools.as_deref(),
            Some(
                [
                    "codemode".to_owned(),
                    "read".to_owned(),
                    "bash".to_owned(),
                    "write".to_owned()
                ]
                .as_slice()
            )
        );
        let csv = "---\ndescription: d\ntools: read, bash, mcp__slim__call\n---\nbody";
        let t = parse_template("c", csv).unwrap();
        assert_eq!(
            t.tools.as_deref(),
            Some(
                [
                    "read".to_owned(),
                    "bash".to_owned(),
                    "mcp__slim__call".to_owned()
                ]
                .as_slice()
            )
        );
        let empty = "---\ndescription: d\ntools: []\n---\nbody";
        assert_eq!(
            parse_template("e", empty).unwrap().tools.as_deref(),
            Some([].as_slice())
        );
    }

    #[test]
    fn template_parse_rejects_missing_description_and_bad_context() {
        let no_desc = parse_template("x", "---\nmodel: m\n---\nbody").unwrap_err();
        assert!(no_desc.contains("description"), "{no_desc}");
        let no_fm = parse_template("x", "just a body").unwrap_err();
        assert!(no_fm.contains("frontmatter"), "{no_fm}");
        let bad_ctx =
            parse_template("x", "---\ndescription: d\ncontext: sideways\n---\nbody").unwrap_err();
        assert!(bad_ctx.contains("fresh or fork"), "{bad_ctx}");
        let unclosed = parse_template("x", "---\ndescription: d\nbody without close").unwrap_err();
        assert!(unclosed.contains("not closed"), "{unclosed}");
    }

    #[test]
    fn template_lookup_by_name() {
        let w = parse_template(
            "worker",
            "---\ndescription: a user worker\n---\nWorker body.\n",
        )
        .unwrap();
        assert_eq!(w.name, "worker");
        assert_eq!(w.context, Context::Fresh);
        assert_eq!(w.tools, None);
        assert_eq!(w.prompt, "Worker body.");
        let registry = vec![w];
        assert!(lookup_template(&registry, "worker").is_some());
        assert!(lookup_template(&registry, "general").is_none());
        assert!(lookup_template(&registry, "bogus").is_none());
    }

    #[test]
    fn template_no_builtin_default() {
        assert_eq!(
            crate::kernel::subagent::default_templates(),
            Vec::<Template>::new()
        );
    }

    #[test]
    fn template_worker_md_file_keeps_worker_name() {
        let root = temp_root("worker-md");
        let project = root.join("project-agents");
        write_template(
            &project,
            "worker",
            "---\ndescription: file worker\n---\nFile worker body.\n",
        );
        let templates = load_templates(None, &project);
        let found = lookup_template(&templates, "worker").expect("worker.md lookup");
        assert_eq!(found.name, "worker");
        assert_eq!(found.description, "file worker");
        assert_eq!(found.prompt, "File worker body.");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn template_load_global_project_override() {
        let root = temp_root("load");
        let global = root.join("global-agents");
        let project = root.join("project-agents");
        write_template(
            &global,
            "finder",
            "---\ndescription: global finder\n---\nGlobal body.\n",
        );
        write_template(
            &project,
            "finder",
            "---\ndescription: project finder\n---\nProject body.\n",
        );
        write_template(&project, "broken", "no frontmatter here\n");
        write_template(
            &project,
            "notes",
            "---\ndescription: not a template body\n---\nB\n",
        );
        fs::write(
            project.join("ignore.txt"),
            "---\ndescription: nope\n---\nB\n",
        )
        .unwrap();

        let enabled = load_templates(Some(&global), &project);
        let names: Vec<&str> = enabled.iter().map(|t| t.name.as_str()).collect();
        assert!(
            !names.contains(&"worker"),
            "no built-in template: {names:?}"
        );
        assert!(names.contains(&"notes"), "{names:?}");
        assert!(
            !names.contains(&"broken"),
            "invalid templates are skipped: {names:?}"
        );
        let finder = lookup_template(&enabled, "finder").expect("finder");
        assert_eq!(
            finder.description, "project finder",
            "project template wins"
        );
        assert_eq!(finder.prompt, "Project body.");

        let empty = load_templates(None, &root.join("nowhere"));
        assert_eq!(empty, Vec::<Template>::new(), "no files, no templates");
        let _ = fs::remove_dir_all(&root);
    }
}
