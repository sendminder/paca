// Exercise a Paca example on loopback with an independent, standard-library client.
// The tiny gRPC fixtures cover the example schemas only. Use check_web.py for generated clients.
package main

import (
	"bytes"
	"encoding/binary"
	"encoding/json"
	"flag"
	"fmt"
	"io"
	"log"
	"mime"
	"net/http"
	"reflect"
	"time"
)

func client(h2 bool) *http.Client {
	protocols := new(http.Protocols)
	protocols.SetHTTP1(!h2)
	protocols.SetUnencryptedHTTP2(h2)
	return &http.Client{
		Timeout:       6 * time.Second,
		Transport:     &http.Transport{Protocols: protocols, DisableCompression: true},
		CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse },
	}
}

func exchange(c *http.Client, req *http.Request, protocol, status int, media string) (*http.Response, []byte) {
	resp, err := c.Do(req)
	if err != nil {
		log.Fatal(err)
	}
	defer resp.Body.Close()
	data, err := io.ReadAll(io.LimitReader(resp.Body, 4097))
	if err != nil {
		log.Fatal(err)
	}
	got, _, err := mime.ParseMediaType(resp.Header.Get("Content-Type"))
	if len(data) > 4096 || resp.ProtoMajor != protocol || resp.StatusCode != status || err != nil || got != media {
		log.Fatalf("%s: unexpected response %s %s, type %q, %d bytes", req.URL.Path, resp.Proto, resp.Status, got, len(data))
	}
	return resp, data
}

func rest(c *http.Client, url, method, body string, status int, expected string) {
	req, err := http.NewRequest(method, url, bytes.NewBufferString(body))
	if err != nil {
		log.Fatal(err)
	}
	if method == http.MethodPost {
		req.Header.Set("Content-Type", "application/json")
	}
	media := "application/json"
	if status != 200 {
		media = "application/problem+json"
	}
	_, data := exchange(c, req, 1, status, media)
	var actual, want map[string]any
	if err := json.Unmarshal(data, &actual); err != nil {
		log.Fatal(err)
	}
	if status != 200 {
		if actual["code"] != expected || actual["status"] != float64(status) {
			log.Fatalf("unexpected problem: %s", data)
		}
	} else if json.Unmarshal([]byte(expected), &want) != nil || !reflect.DeepEqual(want, actual) {
		log.Fatalf("unexpected JSON: %s", data)
	}
	fmt.Printf("%s %s -> HTTP %d\n", method, req.URL.Path, status)
}

func frame(data []byte) []byte {
	header := make([]byte, 5)
	binary.BigEndian.PutUint32(header[1:], uint32(len(data)))
	return append(header, data...)
}

func unary(c *http.Client, url string, request, expected []byte, timeout, status string) {
	req, err := http.NewRequest(http.MethodPost, url, bytes.NewReader(frame(request)))
	if err != nil {
		log.Fatal(err)
	}
	req.Header.Set("Content-Type", "application/grpc")
	req.Header.Set("Te", "trailers")
	req.Header.Set("Grpc-Timeout", timeout)
	reply, data := exchange(c, req, 2, 200, "application/grpc")
	// Trailers-only errors send the status in the initial header block.
	got := reply.Trailer.Get("Grpc-Status")
	if got == "" {
		got = reply.Header.Get("Grpc-Status")
	}
	var want []byte
	if status == "0" {
		want = frame(expected)
	}
	if got != status || !bytes.Equal(data, want) {
		log.Fatalf("%s: got gRPC %q, %x; expected %s, %x", req.URL.Path, got, data, status, want)
	}
	fmt.Printf("%s timeout=%s -> gRPC %s\n", req.URL.Path, timeout, status)
}

// Stock messages have consecutive int32 fields starting at tag 1.
// The proto3 default value 0 is omitted. Negative int32 uses a 64-bit varint.
func stockMessage(values ...int32) []byte {
	var data []byte
	for index, n := range values {
		if n != 0 {
			data = append(data, byte((index+1)<<3))
			data = binary.AppendUvarint(data, uint64(n))
		}
	}
	return data
}

func main() {
	hp := flag.Int("http", 8080, "HTTP loopback port")
	gp := flag.Int("grpc", 9090, "gRPC loopback port")
	flag.Parse()
	if *hp < 1 || *hp > 65535 || *gp < 1 || *gp > 65535 || flag.NArg() != 1 {
		log.Fatal("usage: probe [-http port] [-grpc port] catalog|echo|stock|queued")
	}
	h, g := client(false), client(true)
	defer h.CloseIdleConnections()
	defer g.CloseIdleConnections()
	base := fmt.Sprintf("http://127.0.0.1:%d", *hp)
	rpc := fmt.Sprintf("http://127.0.0.1:%d", *gp)
	switch flag.Arg(0) {
	case "catalog":
		rest(h, base+"/v1/items/7", "GET", "", 200, `{"id":7,"name":"pen"}`)
		rest(h, base+"/v1/items/0", "GET", "", 400, "InvalidId")
		rest(h, base+"/v1/items/8", "GET", "", 404, "Missing")
		path := rpc + "/catalog.v1.Catalog/GetItem"
		item := []byte{8, 7, 18, 3, 'p', 'e', 'n'}
		unary(g, path, []byte{8, 7}, item, "3S", "0")
		unary(g, path, nil, nil, "3S", "3")
		unary(g, path, []byte{8, 8}, nil, "3S", "5")
		unary(g, path, []byte{8, 7}, nil, "0n", "4")
		unary(g, path, []byte{8, 7}, nil, "1n", "4")
		unary(g, path, []byte{8, 7}, nil, "bad", "3")
		unary(g, path, []byte{8, 7}, item, "3S", "0")
	case "stock":
		const max = 1<<31 - 1
		for _, tc := range []struct {
			current, delta int32
			httpStatus     int
			grpcStatus     string
			remaining      int32
			problem        string
		}{
			{7, -2, 200, "0", 5, ""},
			{7, -7, 200, "0", 0, ""},
			{7, -8, 409, "9", 0, "InsufficientStock"},
			{-1, 1, 400, "3", 0, "InvalidStock"},
			{max, 1, 422, "11", 0, "Overflow"},
			{max, -1 << 31, 409, "9", 0, "InsufficientStock"},
			{max, 0, 200, "0", max, ""},
			{0, 0, 200, "0", 0, ""},
		} {
			body := fmt.Sprintf(`{"current":%d,"delta":%d}`, tc.current, tc.delta)
			want := tc.problem
			if tc.httpStatus == 200 {
				want = fmt.Sprintf(`{"remaining":%d}`, tc.remaining)
			}
			rest(h, base+"/v1/stock/preview", "POST", body, tc.httpStatus, want)
			unary(g, rpc+"/stock.v1.Inventory/PreviewStock", stockMessage(tc.current, tc.delta),
				stockMessage(tc.remaining), "3S", tc.grpcStatus)
		}
	case "queued":
		// The runtime test holds all active permits. Our transport timeout
		// is deliberately longer than the deadline signalled to the server.
		unary(g, rpc+"/echo.v1.Echo/EchoPayload", []byte{10, 2, 'o', 'k'}, nil, "80m", "4")
	case "echo":
		const body = `{"text":"paca","sequence":"7","active":true,"data":"AP8B"}`
		rest(h, base+"/v1/echo", "POST", body, 200, body)
		msg := []byte{10, 4, 'p', 'a', 'c', 'a', 16, 7, 24, 1, 34, 3, 0, 255, 1}
		unary(g, rpc+"/echo.v1.Echo/EchoPayload", msg, msg, "3S", "0")
	default:
		log.Fatal("choose catalog, echo, stock or queued")
	}
}
