//go:build !windows

package prompty

import (
	"path/filepath"
	"syscall"
	"testing"
)

func TestLoadFifoFileModelRejected(t *testing.T) {
	t.Setenv(TrustedEndpointsEnv, "")
	dir := t.TempDir()
	if err := syscall.Mkfifo(filepath.Join(dir, "model.json"), 0o644); err != nil {
		t.Skipf("mkfifo unavailable: %v", err)
	}
	_, err := LoadPromptyFile(writeModelPrompty(t, dir, "model.json"))
	expectLoadErrorKind(t, err, "file_reference")
}
