package logging

import (
	"bytes"
	"encoding/json"
	"fmt"
	"log/slog"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func TestLinesAreFlatJSONWithReservedAttributes(t *testing.T) {
	var buf bytes.Buffer
	slog.New(JSON(&buf, "test")).Info("tool call", "tool", "shopping_list", "ms", 3, "ok", true)

	var line map[string]any
	if err := json.Unmarshal(buf.Bytes(), &line); err != nil {
		t.Fatal(err)
	}
	want := map[string]any{"message": "tool call", "level": "INFO", "service": "chatice", "env": "test",
		"version": Version, "tool": "shopping_list", "ms": 3.0, "ok": true}
	for k, v := range want {
		if line[k] != v {
			t.Errorf("%s = %v, want %v", k, line[k], v)
		}
	}
	if ts, _ := line["timestamp"].(string); !strings.Contains(ts, "T") || !strings.HasSuffix(ts, "Z") {
		t.Errorf("timestamp %q", ts)
	}
}

func TestDailyFilesKeepAWeek(t *testing.T) {
	dir := t.TempDir()
	for day := 1; day <= 10; day++ {
		os.WriteFile(filepath.Join(dir, fmt.Sprintf("chatice.2020-01-%02d.jsonl", day)), []byte("{}\n"), 0o640)
	}
	d := &Daily{Dir: dir, Now: func() time.Time { return time.Date(2020, 1, 11, 9, 0, 0, 0, time.Local) }}
	d.Write([]byte("{}\n"))
	d.Close()

	left, _ := filepath.Glob(filepath.Join(dir, "*.jsonl"))
	if len(left) != Keep || !strings.HasSuffix(left[len(left)-1], "2020-01-11.jsonl") {
		t.Fatalf("left %v", left)
	}
}
