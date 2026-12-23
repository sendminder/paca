// Loopback HTTP reference for the Paca catalog and echo benchmark cases.
// Build this file on its own with the Go standard library.
package main

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"os"
	"os/signal"
	"strconv"
	"strings"
	"syscall"
	"time"
)

const limit = 1 << 20

var slots = make(chan struct{}, 128)
var admitted = make(chan struct{}, 192)

type Item struct {
	ID   int32  `json:"id"`
	Name string `json:"name"`
}

type Problem struct {
	Type   string `json:"type"`
	Title  string `json:"title"`
	Status int    `json:"status"`
	Code   string `json:"code"`
}

type Payload struct {
	Text     *string `json:"text"`
	Sequence *int64  `json:"sequence,string"`
	Active   *bool   `json:"active"`
	Data     *[]byte `json:"data"`
}

func send(w http.ResponseWriter, status int, media string, value any) {
	buf, err := json.Marshal(value)
	if err != nil || len(buf) > limit {
		http.Error(w, "Internal", 500)
		return
	}
	w.Header().Set("Content-Type", media)
	w.Header().Set("Cache-Control", "no-store")
	w.Header().Set("X-Content-Type-Options", "nosniff")
	w.WriteHeader(status)
	_, _ = w.Write(buf)
}

func problem(w http.ResponseWriter, status int, code string) {
	title := http.StatusText(status)
	if status == 413 {
		title = "Payload Too Large"
	}
	send(w, status, "application/problem+json", Problem{"about:blank", title, status, code})
}

func handle(w http.ResponseWriter, r *http.Request) {
	select {
	case admitted <- struct{}{}:
		defer func() { <-admitted }()
	default:
		problem(w, 503, "Busy")
		return
	}
	select {
	case slots <- struct{}{}:
		defer func() { <-slots }()
	case <-r.Context().Done():
		return
	}
	if r.URL.Path == "/readyz" || r.URL.Path == "/livez" {
		send(w, 200, "application/json", struct {
			OK bool `json:"ok"`
		}{true})
		return
	}
	catalog := strings.HasPrefix(r.URL.Path, "/v1/items/") && strings.Count(r.URL.Path, "/") == 3
	if !catalog && r.URL.Path != "/v1/echo" {
		problem(w, 404, "RouteNotFound")
		return
	}
	if (catalog && r.Method != "GET") || (!catalog && r.Method != "POST") {
		problem(w, 405, "MethodNotAllowed")
		return
	}
	if !catalog {
		media, _, _ := strings.Cut(r.Header.Get("Content-Type"), ";")
		if !strings.EqualFold(strings.TrimSpace(media), "application/json") {
			problem(w, 415, "ExpectedJson")
			return
		}
	}
	if r.Header.Get("Content-Encoding") != "" {
		problem(w, 415, "UnsupportedEncoding")
		return
	}
	body, err := io.ReadAll(http.MaxBytesReader(w, r.Body, limit))
	if err != nil {
		var tooLarge *http.MaxBytesError
		if errors.As(err, &tooLarge) {
			problem(w, 413, "BodyTooLarge")
		} else {
			problem(w, 400, "InvalidRequest")
		}
		return
	}
	if catalog {
		id, err := strconv.ParseInt(strings.TrimPrefix(r.URL.Path, "/v1/items/"), 10, 32)
		switch {
		case err != nil || len(body) != 0:
			problem(w, 400, "InvalidRequest")
		case id < 1:
			problem(w, 400, "InvalidId")
		case id != 7:
			problem(w, 404, "Missing")
		default:
			send(w, 200, "application/json", Item{int32(id), "pen"})
		}
		return
	}
	var payload Payload
	d := json.NewDecoder(bytes.NewReader(body))
	d.DisallowUnknownFields()
	if d.Decode(&payload) != nil || d.Decode(new(any)) != io.EOF || payload.Text == nil || payload.Sequence == nil || payload.Active == nil || payload.Data == nil {
		problem(w, 400, "InvalidRequest")
		return
	}
	send(w, 200, "application/json", payload)
}

func main() {
	ln, err := net.Listen("tcp4", "127.0.0.1:0")
	if err != nil {
		panic(err)
	}
	stop, cancel := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer cancel()
	srv := http.Server{Handler: http.HandlerFunc(handle), MaxHeaderBytes: 16 << 10, ReadTimeout: 3 * time.Second,
		ReadHeaderTimeout: 3 * time.Second, WriteTimeout: 3 * time.Second, IdleTimeout: 3 * time.Second}
	done := make(chan error, 1)
	go func() { done <- srv.Serve(ln) }()
	fmt.Fprintf(os.Stderr, "Go HTTP listening on %s\n", ln.Addr())
	select {
	case <-stop.Done():
		ctx, end := context.WithTimeout(context.Background(), 10*time.Second)
		defer end()
		if err := srv.Shutdown(ctx); err != nil {
			panic(err)
		}
	case err := <-done:
		panic(err)
	}
}
