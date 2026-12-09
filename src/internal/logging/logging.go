// Package logging writes one flat JSON object per line to daily files (a week kept), plus
// readable text on stderr. Keys follow Datadog's reserved attributes (also read as-is by Loki,
// Elastic and Vector): timestamp, level, message, service, version, env.
package logging

import (
	"io"
	"log/slog"
	"os"
	"path/filepath"
	"slices"
	"sync"
	"time"
)

const service = "chatice"

// Version is set at build time with -ldflags "-X chatice/src/internal/logging.Version=...".
var Version = "dev"

// Keep is how many daily files survive.
const Keep = 7

// Init installs the default logger and returns the file to close on exit.
func Init(dir, env string) io.Closer {
	files := &Daily{Dir: dir}
	slog.SetDefault(slog.New(slog.NewMultiHandler(
		JSON(files, env),
		slog.NewTextHandler(os.Stderr, nil),
	)))

	return files
}

// JSON is the file format, over any writer.
func JSON(w io.Writer, env string) slog.Handler {
	return slog.NewJSONHandler(w, &slog.HandlerOptions{ReplaceAttr: func(groups []string, a slog.Attr) slog.Attr {
		if len(groups) == 0 {
			switch a.Key {
			case slog.TimeKey:
				a.Key = "timestamp"
				a.Value = slog.StringValue(a.Value.Time().UTC().Format("2006-01-02T15:04:05.000Z"))
			case slog.MessageKey:
				a.Key = "message"
			}
		}

		return a
	}}).WithAttrs([]slog.Attr{slog.String("service", service), slog.String("version", Version), slog.String("env", env)})
}

// Daily writes to dir/chatice.YYYY-MM-DD.jsonl, opening a new file each day and pruning old ones.
type Daily struct {
	Dir string
	Now func() time.Time

	mu   sync.Mutex
	day  string
	file *os.File
}

func (d *Daily) Write(p []byte) (int, error) {
	d.mu.Lock()
	defer d.mu.Unlock()
	now := time.Now
	if d.Now != nil {
		now = d.Now
	}
	if day := now().Format(time.DateOnly); day != d.day || d.file == nil {
		if d.file != nil {
			d.file.Close()
		}
		os.MkdirAll(d.Dir, 0o750)
		f, err := os.OpenFile(filepath.Join(d.Dir, service+"."+day+".jsonl"), os.O_CREATE|os.O_APPEND|os.O_WRONLY, 0o640)
		if err != nil {
			// A failed log write must never take the app down.
			return len(p), nil
		}
		d.file, d.day = f, day
		d.prune()
	}
	d.file.Write(p)

	return len(p), nil
}

func (d *Daily) prune() {
	old, _ := filepath.Glob(filepath.Join(d.Dir, service+".*.jsonl"))
	slices.Sort(old)
	for len(old) > Keep {
		os.Remove(old[0])
		old = old[1:]
	}
}

func (d *Daily) Close() error {
	d.mu.Lock()
	defer d.mu.Unlock()
	if d.file == nil {
		return nil
	}

	return d.file.Close()
}
