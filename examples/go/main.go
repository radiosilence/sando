// A site on sando in Go, on the standard library alone: a page rendered by
// html/template that links its stylesheet by the name sdo published it
// under, and the published assets served beside it.
package main

import (
	"context"
	"embed"
	"encoding/json"
	"errors"
	"fmt"
	"html/template"
	"log"
	"net/http"
	"os"
	"os/signal"
	"path/filepath"
	"strings"
	"sync"
	"syscall"
	"time"
)

//go:embed templates
var templates embed.FS

func main() {
	assets, err := openAssets(os.Getenv("SANDO_ASSETS"))
	if err != nil {
		log.Fatal(err)
	}
	pages := template.Must(template.New("").
		Funcs(template.FuncMap{"asset": assets.href}).
		ParseFS(templates, "templates/*.html"))

	mux := http.NewServeMux()
	mux.HandleFunc("GET /healthz", func(w http.ResponseWriter, _ *http.Request) {
		fmt.Fprint(w, "ok")
	})
	mux.HandleFunc("GET /{$}", func(w http.ResponseWriter, _ *http.Request) {
		data := map[string]any{"Stack": []string{"net/http", "html/template", "embed"}}
		if err := pages.ExecuteTemplate(w, "index.html", data); err != nil {
			log.Print(err)
		}
	})
	mux.Handle("GET /", assets)

	server := &http.Server{Addr: os.Getenv("SANDO_ADDR"), Handler: mux}
	stopped, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()
	go func() {
		<-stopped.Done()
		server.Shutdown(context.Background())
	}()
	if err := server.ListenAndServe(); !errors.Is(err, http.ErrServerClosed) {
		log.Fatal(err)
	}
}

// assets are the files sdo published into SANDO_ASSETS, with the manifest
// naming each: style.css as style.1a2b3c4d.css.
type assets struct {
	dir      string
	manifest string

	mu     sync.Mutex
	stamp  time.Time
	size   int64
	names  map[string]string // source name to published name
	hashed map[string]bool   // published name to whether it carries a hash
}

func openAssets(dir string) (*assets, error) {
	a := &assets{dir: dir, manifest: filepath.Join(dir, "sando-manifest.json")}
	info, err := os.Stat(a.manifest)
	if err != nil {
		return nil, err
	}
	return a, a.read(info)
}

func (a *assets) read(info os.FileInfo) error {
	data, err := os.ReadFile(a.manifest)
	if err != nil {
		return err
	}
	var names map[string]string
	if err := json.Unmarshal(data, &names); err != nil {
		return err
	}
	hashed := make(map[string]bool, len(names))
	for source, published := range names {
		hashed[published] = published != source
	}
	a.names, a.hashed, a.stamp, a.size = names, hashed, info.ModTime(), info.Size()
	return nil
}

// current reads the manifest again when it has changed on disk, since
// sdo dev publishes a changed stylesheet under its new name without
// restarting the app. A manifest it cannot read leaves the last one.
func (a *assets) current() (map[string]string, map[string]bool) {
	a.mu.Lock()
	defer a.mu.Unlock()
	info, err := os.Stat(a.manifest)
	if err == nil && (!info.ModTime().Equal(a.stamp) || info.Size() != a.size) {
		if err := a.read(info); err != nil {
			log.Print(err)
		}
	}
	return a.names, a.hashed
}

// href is the URL of the asset published for name, for templates.
func (a *assets) href(name string) (string, error) {
	names, _ := a.current()
	published, ok := names[name]
	if !ok {
		return "", fmt.Errorf("no asset %q", name)
	}
	return "/" + published, nil
}

// ServeHTTP serves each published name, a hashed one to be cached for a
// year and a fixed one for an hour, and anything else as not found.
func (a *assets) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	name := strings.TrimPrefix(r.URL.Path, "/")
	_, published := a.current()
	hashed, ok := published[name]
	if !ok {
		http.NotFound(w, r)
		return
	}
	if hashed {
		w.Header().Set("Cache-Control", "public, max-age=31536000, immutable")
	} else {
		w.Header().Set("Cache-Control", "public, max-age=3600")
	}
	http.ServeFile(w, r, filepath.Join(a.dir, name))
}
