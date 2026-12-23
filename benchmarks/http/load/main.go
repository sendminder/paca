// Send a bounded, fixed-rate stream of HTTP/1.1 requests to an ephemeral loopback port.
package main

import (
	"bytes"
	"encoding/json"
	"flag"
	"fmt"
	"io"
	"net/http"
	"os"
	"sort"
	"strconv"
	"sync"
	"time"
)

type workload struct {
	url  string
	size int
}

func (w workload) data() ([]byte, int) {
	if w.size == 0 {
		return []byte(`{"id":7,"name":"pen"}`), 0
	}
	const prefix = `{"text":"`
	const suffix = `","sequence":"1000000000","active":false,"data":"AP8B"}`
	data := append([]byte(prefix), bytes.Repeat([]byte{'a'}, w.size-len(prefix)-len(suffix))...)
	data = append(data, suffix...)
	return data, bytes.Index(data, []byte("1000000000"))
}

func (w workload) request(client *http.Client, buf []byte, offset, index int) bool {
	method := "GET"
	var body io.Reader
	if w.size != 0 {
		method = "POST"
		copy(buf[offset:], strconv.Itoa(1_000_000_000+index))
		// Each HTTP request owns its bytes until the transport finishes reading.
		body = bytes.NewReader(bytes.Clone(buf))
	}
	req, err := http.NewRequest(method, w.url, body)
	if err != nil {
		return false
	}
	if method == "POST" {
		req.Header.Set("Content-Type", "application/json")
	}
	resp, err := client.Do(req)
	if err != nil {
		return false
	}
	defer resp.Body.Close()
	reply, err := io.ReadAll(io.LimitReader(resp.Body, int64(len(buf)+1)))
	return err == nil && resp.StatusCode == 200 && resp.Header.Get("Content-Type") == "application/json" && bytes.Equal(reply, buf)
}

type sample struct {
	scheduled    bool
	latency, lag time.Duration
}
type report struct {
	Offered             int         `json:"offered"`
	OK                  int         `json:"ok"`
	Errors              int         `json:"errors"`
	Dropped             int         `json:"dropped"`
	Elapsed             float64     `json:"seconds"`
	SuccessfulPerSecond float64     `json:"success_per_second"`
	P50                 float64     `json:"p50_ms"`
	P95                 float64     `json:"p95_ms"`
	P99                 float64     `json:"p99_ms"`
	StartedP50          float64     `json:"started_p50_ms"`
	StartedP99          float64     `json:"started_p99_ms"`
	DispatchP99         float64     `json:"dispatch_p99_ms"`
	Histogram           map[int]int `json:"latency_us"`
}

func percentile(data []time.Duration, percent int) float64 {
	if len(data) == 0 {
		return 0
	}
	return float64(data[(len(data)*percent+99)/100-1]) / float64(time.Millisecond)
}

func batch(w workload, client *http.Client, workers, rate, seconds int) report {
	n := seconds * rate
	jobs := make(chan int, workers)
	results := make([]sample, n)
	var wg sync.WaitGroup
	start := time.Now().Add(20 * time.Millisecond)
	due := func(i int) time.Time { return start.Add(time.Duration(i) * time.Second / time.Duration(rate)) }
	for range workers {
		wg.Add(1)
		go func() {
			defer wg.Done()
			data, offset := w.data()
			for i := range jobs {
				goal := due(i)
				lag := time.Since(goal)
				ok := w.request(client, data, offset, i)
				record := sample{scheduled: true, lag: lag}
				if ok {
					record.latency = time.Since(goal)
				}
				results[i] = record
			}
		}()
	}
	for i := 0; i < n; i++ {
		if wait := time.Until(due(i)); wait > 0 {
			time.Sleep(wait)
		}
		select {
		case jobs <- i:
		default:
		}
	}
	close(jobs)
	wg.Wait()
	elapsed := max(float64(seconds), time.Since(start).Seconds())
	r := report{Offered: n, Elapsed: elapsed, Histogram: map[int]int{}}
	durations := make([]time.Duration, 0, n)
	started := make([]time.Duration, 0, n)
	lags := make([]time.Duration, 0, n)
	for _, record := range results {
		if !record.scheduled {
			r.Dropped++
			continue
		}
		lags = append(lags, record.lag)
		if record.latency == 0 {
			r.Errors++
			continue
		}
		started = append(started, record.latency-record.lag)
		durations = append(durations, record.latency)
		r.Histogram[int(record.latency.Microseconds())]++
	}
	sort.Slice(durations, func(i, j int) bool { return durations[i] < durations[j] })
	sort.Slice(lags, func(i, j int) bool { return lags[i] < lags[j] })
	r.OK = len(durations)
	r.SuccessfulPerSecond = float64(r.OK) / elapsed
	r.P50 = percentile(durations, 50)
	r.P95 = percentile(durations, 95)
	r.P99 = percentile(durations, 99)
	sort.Slice(started, func(i, j int) bool { return started[i] < started[j] })
	r.StartedP50 = percentile(started, 50)
	r.StartedP99 = percentile(started, 99)
	r.DispatchP99 = percentile(lags, 99)
	return r
}

func main() {
	port := flag.Int("port", 0, "loopback server port")
	size := flag.Int("size", 0, "GET for 0, POST bytes for 1024 or 65536")
	workers := flag.Int("workers", 16, "bounded client workers")
	rate := flag.Int("rate", 1000, "scheduled requests per second")
	seconds := flag.Int("seconds", 5, "measurement seconds")
	warm := flag.Int("warmup", 2, "warm-up seconds")
	syncStart := flag.Bool("sync", false, "wait for the driver after warm-up")
	flag.Parse()
	if *port < 1 || *port > 65535 || (*size != 0 && *size != 1024 && *size != 65536) || *workers < 1 || *workers > 256 || *rate < 1 || *rate > 100_000 || *seconds < 1 || *seconds > 1800 || *warm < 0 || *warm > 300 || max(*seconds, *warm) > 5_000_000 / *rate {
		fmt.Fprintln(os.Stderr, "invalid loopback workload")
		os.Exit(2)
	}
	path := "/v1/items/7"
	if *size > 0 {
		path = "/v1/echo"
	}
	w := workload{fmt.Sprintf("http://127.0.0.1:%d%s", *port, path), *size}
	transport := &http.Transport{DisableCompression: true, MaxIdleConns: *workers, MaxIdleConnsPerHost: *workers, MaxConnsPerHost: *workers}
	defer transport.CloseIdleConnections()
	client := &http.Client{Transport: transport, Timeout: 3 * time.Second, CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}
	if *warm > 0 {
		r := batch(w, client, *workers, *rate, *warm)
		if r.Errors > 0 || r.Dropped > 0 {
			fmt.Fprintln(os.Stderr, "warm-up failures", r.Errors, r.Dropped)
			os.Exit(1)
		}
	}
	if *syncStart {
		fmt.Println("ready")
		var signal [1]byte
		if _, err := io.ReadFull(os.Stdin, signal[:]); err != nil {
			os.Exit(1)
		}
	}
	if err := json.NewEncoder(os.Stdout).Encode(batch(w, client, *workers, *rate, *seconds)); err != nil {
		panic(err)
	}
}
