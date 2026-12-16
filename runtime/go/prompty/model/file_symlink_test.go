package prompty

import (
	"errors"
	"os"
	"path/filepath"
	"testing"
)

// twoHopFixture creates root/external/secret.txt, root/prompts, and a relative
// prompts/sub -> .. link. It skips the test when symlinks are unavailable.
func twoHopFixture(t *testing.T) string {
	t.Helper()
	root := t.TempDir()
	if err := os.MkdirAll(filepath.Join(root, "external"), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(root, "external", "secret.txt"), []byte("secret"), 0o644); err != nil {
		t.Fatal(err)
	}
	promptDir := filepath.Join(root, "prompts")
	if err := os.MkdirAll(promptDir, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink("..", filepath.Join(promptDir, "sub")); err != nil {
		t.Skipf("symlinks are not available: %v", err)
	}
	return promptDir
}

func writeDescriptionPrompty(t *testing.T, dir, ref string) string {
	t.Helper()
	p := filepath.Join(dir, "t.prompty")
	content := "---\nname: t\ndescription: \"${file:" + ref + "}\"\n---\nHello\n"
	if err := os.WriteFile(p, []byte(content), 0o644); err != nil {
		t.Fatal(err)
	}
	return p
}

func expectFileTraversal(t *testing.T, err error) {
	t.Helper()
	var le *LoadError
	if !errors.As(err, &le) || le.Kind != "file_traversal" {
		t.Fatalf("expected file_traversal LoadError, got %v", err)
	}
}

func TestLoadFileTwoHopDirectorySymlinkEscapeRejected(t *testing.T) {
	t.Setenv(TrustedEndpointsEnv, "")
	promptDir := twoHopFixture(t)
	if err := os.Symlink(filepath.Join("sub", "external"), filepath.Join(promptDir, "assets")); err != nil {
		t.Fatal(err)
	}
	_, err := LoadPromptyFile(writeDescriptionPrompty(t, promptDir, "assets/secret.txt"))
	expectFileTraversal(t, err)
}

func TestLoadFileTwoHopLeafSymlinkEscapeRejected(t *testing.T) {
	t.Setenv(TrustedEndpointsEnv, "")
	promptDir := twoHopFixture(t)
	if err := os.Symlink(filepath.Join("sub", "external", "secret.txt"), filepath.Join(promptDir, "notes.txt")); err != nil {
		t.Fatal(err)
	}
	_, err := LoadPromptyFile(writeDescriptionPrompty(t, promptDir, "notes.txt"))
	expectFileTraversal(t, err)
}

func TestLoadFileInBundleSymlinkLoads(t *testing.T) {
	t.Setenv(TrustedEndpointsEnv, "")
	promptDir := filepath.Join(t.TempDir(), "prompts")
	if err := os.MkdirAll(filepath.Join(promptDir, "real"), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(promptDir, "real", "info.txt"), []byte("in bundle"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink("real", filepath.Join(promptDir, "docs")); err != nil {
		t.Skipf("symlinks are not available: %v", err)
	}
	agent, err := LoadPromptyFile(writeDescriptionPrompty(t, promptDir, "docs/info.txt"))
	if err != nil {
		t.Fatal(err)
	}
	if agent.Description == nil || *agent.Description != "in bundle" {
		t.Fatalf("expected description %q, got %v", "in bundle", agent.Description)
	}
}
