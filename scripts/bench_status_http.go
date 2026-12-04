// Used by bench_status_http.py against its temporary loopback HTTP listeners.
package main

import (
	"bufio"
	"encoding/base64"
	"encoding/binary"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"maps"
	"math"
	"net"
	"net/http"
	"os"
	"slices"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"syscall"
	"time"
)

type client struct {
	conn    net.Conn
	reader  *bufio.Reader
	request string
	want    status
}

type status struct {
	ID       string  `json:"submission_id"`
	Problem  string  `json:"problem_id"`
	Revision string  `json:"revision"`
	State    string  `json:"state"`
	Result   *string `json:"result"`
	Score    *int    `json:"score_basis_points"`
}

func submission(index int) string {
	return fmt.Sprintf("bench-sub-%d", index)
}

func request(address, id, token string, cookie bool) string {
	auth := "Authorization: Bearer "
	if cookie {
		auth = "Cookie: __Host-codenexus_session="
	}
	return fmt.Sprintf("GET /v2/submissions/%s/status HTTP/1.1\r\nHost: %s\r\n%s%s\r\n\r\n", id, address, auth, token)
}

func token(index int) string {
	var raw [32]byte
	binary.BigEndian.PutUint64(raw[24:], uint64(index))
	return base64.RawURLEncoding.EncodeToString(raw[:])
}

func open(address string, index int, sourcePort *atomic.Int32, cookie bool) (*client, error) {
	dialer := net.Dialer{Timeout: 15 * time.Second}
	var conn net.Conn
	for {
		if sourcePort != nil {
			port := int(sourcePort.Add(1))
			if port >= 49000 {
				return nil, fmt.Errorf("local source port range exhausted")
			}
			dialer.LocalAddr = &net.TCPAddr{IP: net.IPv4(127, 0, 0, 1), Port: port}
		}
		var err error
		conn, err = dialer.Dial("tcp4", address)
		if err == nil {
			// This loopback client closes only after validating the final reply.
			// Release its dedicated source ports for back-to-back large cohorts.
			if tcp, ok := conn.(*net.TCPConn); ok && sourcePort != nil {
				if err := tcp.SetLinger(0); err != nil {
					conn.Close()
					return nil, err
				}
			}
			break
		}
		if sourcePort == nil || !errors.Is(err, syscall.EADDRINUSE) {
			return nil, err
		}
	}
	id := submission(index)
	want := status{ID: id, Problem: "bench-problem", Revision: "r1", State: "queued"}
	switch index % 3 {
	case 1:
		want.State = "running"
	case 2:
		result, score := "accepted", 10000
		want.State, want.Result, want.Score = "finished", &result, &score
	}
	return &client{conn, bufio.NewReaderSize(conn, 1024), request(address, id, token(index), cookie), want}, nil
}

func (c *client) read(request string, code int) error {
	if err := c.conn.SetDeadline(time.Now().Add(60 * time.Second)); err != nil {
		return err
	}
	if _, err := io.WriteString(c.conn, request); err != nil {
		return err
	}
	response, err := http.ReadResponse(c.reader, nil)
	if err != nil {
		return err
	}
	body, err := io.ReadAll(io.LimitReader(response.Body, 8193))
	response.Body.Close()
	if err != nil {
		return err
	}
	if len(body) > 8192 || response.Close || response.StatusCode != code {
		return fmt.Errorf("unexpected response: HTTP %d, close=%t, bytes=%d", response.StatusCode, response.Close, len(body))
	}
	if code != http.StatusOK {
		return nil
	}
	var got status
	if err := json.Unmarshal(body, &got); err != nil {
		return err
	}
	gotResult, gotScore := got.Result, got.Score
	got.Result, got.Score = c.want.Result, c.want.Score
	if got != c.want || !same(gotResult, c.want.Result) || !same(gotScore, c.want.Score) {
		return fmt.Errorf("unexpected status for %s (got id=%s state=%s)", c.want.ID, got.ID, got.State)
	}
	return nil
}

func same[T comparable](a, b *T) bool {
	if a == nil || b == nil {
		return a == b
	}
	return *a == *b
}

func emit(value any) {
	if err := json.NewEncoder(os.Stdout).Encode(value); err != nil {
		panic(err)
	}
}

type metrics struct {
	Phase               string  `json:"phase"`
	Connections         int     `json:"connections"`
	Round               int     `json:"round"`
	Requests            int     `json:"requests"`
	Errors              int     `json:"errors"`
	FirstError          string  `json:"first_error,omitempty"`
	Seconds             float64 `json:"seconds"`
	RequestsPerSecond   float64 `json:"requests_per_second"`
	P50                 float64 `json:"p50_ms"`
	P95                 float64 `json:"p95_ms"`
	P99                 float64 `json:"p99_ms"`
	FirstDispatchSpread float64 `json:"first_dispatch_spread_ms"`
	IntervalMs          float64 `json:"interval_ms,omitempty"`
}

type sample struct {
	elapsed time.Duration
	err     error
	group   int
}

func millis(duration time.Duration) float64 {
	return duration.Seconds() * 1000
}

func measure(clients []*client, phase string, round, reads int, interval time.Duration) bool {
	var ready, done sync.WaitGroup
	release := make(chan struct{})
	var begin time.Time
	samples := make([]sample, len(clients)*reads)
	started := make([]time.Time, len(clients))
	ready.Add(len(clients))
	done.Add(len(clients))
	for index, c := range clients {
		go func() {
			defer done.Done()
			ready.Done()
			<-release
			offset := interval * time.Duration(index) / time.Duration(len(clients))
			time.Sleep(time.Until(begin.Add(offset)))
			started[index] = time.Now()
			for read := range reads {
				if read > 0 && interval > 0 {
					time.Sleep(time.Until(begin.Add(offset + time.Duration(read)*interval)))
				}
				sent := time.Now()
				err := c.read(c.request, http.StatusOK)
				samples[index*reads+read] = sample{time.Since(sent), err, int(sent.Sub(begin) / (5 * time.Second))}
				if err != nil {
					for missed := read + 1; missed < reads; missed++ {
						samples[index*reads+missed].err = err
					}
					return
				}
			}
		}()
	}
	ready.Wait()
	begin = time.Now()
	close(release)
	done.Wait()
	time.Sleep(time.Until(begin.Add(time.Duration(reads) * interval)))
	seconds := time.Since(begin).Seconds()
	result := metrics{Phase: phase, Connections: len(clients), Round: round, Requests: len(samples),
		Seconds: seconds, IntervalMs: millis(interval)}
	latencies := make([]time.Duration, 0, len(samples))
	for _, s := range samples {
		if s.err == nil {
			latencies = append(latencies, s.elapsed)
		} else {
			result.Errors++
			if result.FirstError == "" {
				result.FirstError = s.err.Error()
			}
		}
	}
	for _, dispatch := range started {
		result.FirstDispatchSpread = max(result.FirstDispatchSpread, millis(dispatch.Sub(begin)))
	}
	result.RequestsPerSecond = float64(len(latencies)) / seconds
	if len(latencies) > 0 {
		slices.Sort(latencies)
		percentile := func(fraction float64) float64 {
			return millis(latencies[int(math.Ceil(fraction*float64(len(latencies))))-1])
		}
		result.P50, result.P95, result.P99 = percentile(.50), percentile(.95), percentile(.99)
	}
	emit(result)
	if interval > 0 && os.Getenv("CN_MIXED_START") != "" {
		windows := make(map[int][]time.Duration)
		failures := make(map[int]int)
		for _, s := range samples {
			if s.err != nil {
				failures[s.group]++
			} else {
				windows[s.group] = append(windows[s.group], s.elapsed)
			}
		}
		for _, group := range slices.Sorted(maps.Keys(windows)) {
			data := windows[group]
			slices.Sort(data)
			emit(map[string]any{"phase": "poll_window", "from_unix_us": begin.Add(time.Duration(group) * 5 * time.Second).UnixMicro(),
				"duration_seconds": 5, "ok": len(data), "errors": failures[group], "p95_ms": millis(data[(95*len(data)-1)/100]),
				"p99_ms": millis(data[(99*len(data)-1)/100])})
		}
	}
	return result.Errors == 0
}

func run(addresses []string, count, rounds, sustained, pollRounds int, cookie bool) error {
	clients := make([]*client, count)
	defer func() {
		for _, c := range clients {
			if c != nil {
				c.conn.Close()
			}
		}
	}()
	begin := time.Now()
	errs := make([]error, count)
	jobs := make(chan int)
	var setup sync.WaitGroup
	var sourcePort *atomic.Int32
	if count > 10000 {
		// macOS allocates automatic client ports from a range of about 16,000.
		sourcePort = &atomic.Int32{}
		sourcePort.Store(9999)
	}
	for range min(count, 128) {
		setup.Go(func() {
			for index := range jobs {
				c, err := open(addresses[index%len(addresses)], index+1, sourcePort, cookie)
				if err == nil {
					clients[index] = c
					err = c.read(c.request, http.StatusOK)
				}
				errs[index] = err
			}
		})
	}
	for index := range clients {
		jobs <- index
	}
	close(jobs)
	setup.Wait()
	for index, err := range errs {
		if err != nil {
			return fmt.Errorf("socket setup or warm-up failed at client %d: %w", index+1, err)
		}
	}
	emit(map[string]any{"phase": "connected_and_warmed", "connections": count, "seconds": time.Since(begin).Seconds()})
	if err := clients[0].read(request(addresses[0], submission(2), token(1), cookie), http.StatusNotFound); err != nil {
		return fmt.Errorf("ownership probe: %w", err)
	}
	if err := clients[0].read(request(addresses[0], submission(1), token(0), cookie), http.StatusUnauthorized); err != nil {
		return fmt.Errorf("authentication probe: %w", err)
	}
	emit(map[string]any{"phase": "access_probes", "cross_owner_status": 404, "invalid_token_status": 401})
	for round := 1; round <= rounds; round++ {
		if !measure(clients, "synchronized", round, 1, 0) {
			return fmt.Errorf("synchronized round %d failed", round)
		}
	}
	if sustained > 0 && !measure(clients, "sustained", 1, sustained, 0) {
		return fmt.Errorf("sustained round failed")
	}
	if pollRounds > 0 {
		if marker := os.Getenv("CN_MIXED_START"); marker != "" {
			if err := os.WriteFile(marker, []byte(strconv.FormatInt(time.Now().UnixMicro(), 10)), 0600); err != nil {
				return err
			}
		}
		if !measure(clients, "staggered_polling", 1, pollRounds, 2500*time.Millisecond) {
			return fmt.Errorf("staggered polling failed")
		}
		if marker := os.Getenv("CN_MIXED_STOP"); marker != "" {
			return os.WriteFile(marker, []byte(strconv.FormatInt(time.Now().UnixMicro(), 10)), 0600)
		}
	}
	return nil
}

func main() {
	binds := flag.String("binds", "", "temporary IPv4 loopback listener addresses")
	count := flag.Int("connections", 300, "simultaneously established TCP connections")
	rounds := flag.Int("rounds", 3, "synchronized GET rounds")
	sustained := flag.Int("sustained", 0, "back-to-back GETs per client after synchronized rounds")
	pollRounds := flag.Int("poll-rounds", 0, "staggered GETs per client at 2.5-second intervals")
	cookie := flag.Bool("cookie", false, "send browser session cookie instead of bearer authorization")
	flag.Parse()
	addresses := strings.Split(*binds, ",")
	for _, address := range addresses {
		host, _, err := net.SplitHostPort(address)
		if err != nil || host != "127.0.0.1" {
			fmt.Fprintln(os.Stderr, "each listener must be on 127.0.0.1")
			os.Exit(2)
		}
	}
	if *count < 2 || *rounds < 0 || *sustained < 0 || *pollRounds < 0 ||
		(*rounds == 0 && *sustained == 0 && *pollRounds == 0) {
		fmt.Fprintln(os.Stderr, "invalid benchmark counts")
		os.Exit(2)
	}
	if err := run(addresses, *count, *rounds, *sustained, *pollRounds, *cookie); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
