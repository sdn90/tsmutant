use std::fs;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

use crate::changes::git::changed_files;
use crate::changes::lines::{ChangedFiles, ChangedLines};

fn ranges(files: &ChangedFiles, path: &str) -> Option<Vec<(usize, usize)>> {
    files
        .of_file(&Path::new("/project").join(path))
        .map(|lines| match lines {
            ChangedLines::All => vec![(1, usize::MAX)],
            ChangedLines::Ranges(ranges) => {
                ranges.iter().cloned().map(|r| r.into_inner()).collect()
            }
        })
}

#[test]
fn hunks_give_the_lines_of_the_new_side() {
    let patch = b"diff --git src/a.ts src/a.ts
index 1..2 100644
--- src/a.ts
+++ src/a.ts
@@ -1 +1,2 @@ export
-one
+one a
+one b
@@ -4,2 +5,0 @@
-gone
-gone
@@ -9 +8 @@
--- src/not-a-header.ts
+++ src/not-a-header.ts
\\ No newline at end of file
diff --git src/gone.ts src/gone.ts
--- src/gone.ts
+++ /dev/null
@@ -1 +0,0 @@
-one
";
    let files = ChangedFiles::parse(Path::new("/project"), patch, b"src/new.ts\0").unwrap();
    assert_eq!(ranges(&files, "src/a.ts"), Some(vec![(1, 2), (8, 8)]));
    assert_eq!(ranges(&files, "src/new.ts"), Some(vec![(1, usize::MAX)]));
    for absent in [
        "src/gone.ts",
        "src/not-a-header.ts",
        "dev/null",
        "/dev/null",
    ] {
        assert_eq!(ranges(&files, absent), None, "{absent}");
    }
}

#[test]
fn quoted_names_and_names_with_spaces_are_read() {
    let patch = b"diff --git a b
+++ \"src/\\303\\251 \\\"x\\\"\\t.ts\"
@@ -0,0 +1 @@
+a
diff --git a b
+++ src/two words.ts\t
@@ -0,0 +1 @@
+a
";
    let files = ChangedFiles::parse(Path::new("/project"), patch, b"").unwrap();
    assert!(ranges(&files, "src/\u{e9} \"x\"\t.ts").is_some());
    assert!(ranges(&files, "src/two words.ts").is_some());
}

#[test]
fn a_hunk_that_cannot_be_read_is_an_error() {
    assert!(ChangedFiles::parse(Path::new("/project"), b"+++ a.ts\n@@ what @@\n", b"").is_err());
}

#[test]
fn a_file_has_its_name_on_disk_when_git_has_another_spelling() {
    let repository = TempDir::new().unwrap();
    let root = fs::canonicalize(repository.path()).unwrap();
    let git = |arguments: &[&str]| {
        let status = Command::new("git")
            .args(["-c", "user.name=test", "-c", "user.email=test@example.com"])
            .args(["-c", "commit.gpgsign=false"])
            .args(arguments)
            .current_dir(&root)
            .status();
        assert!(status.unwrap().success());
    };
    git(&["init", "--quiet"]);
    let decomposed = "cafe\u{301}.ts";
    for directory in ["App", "other"] {
        fs::create_dir(root.join(directory)).unwrap();
        fs::write(root.join(directory).join(decomposed), "one\n").unwrap();
    }
    git(&["add", "."]);
    git(&["commit", "--quiet", "--message", "first"]);
    let project = if root.join("app").exists() {
        fs::rename(root.join("App"), root.join("app")).unwrap();
        root.join("app")
    } else {
        root.join("App")
    };
    for changed in [&project, &root.join("other")] {
        fs::write(changed.join(decomposed), "one\ntwo\n").unwrap();
    }
    fs::write(project.join("new.ts"), "one\n").unwrap();
    let files = changed_files(&project, "HEAD").unwrap();
    let in_project = project.join(decomposed);
    assert_eq!(
        ranges(&files, in_project.to_str().unwrap()),
        Some(vec![(2, 2)])
    );
    assert_eq!(
        files.of_file(&project.join("new.ts")),
        Some(&ChangedLines::All)
    );
    assert_eq!(files.of_file(&root.join("other").join(decomposed)), None);
}
