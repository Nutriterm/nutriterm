package main

import (
	"archive/zip"
	"bufio"
	"bytes"
	"compress/gzip"
	"encoding/json"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

type transferRecorder struct {
	*httptest.ResponseRecorder
	read, write time.Time
}

func (r *transferRecorder) SetReadDeadline(t time.Time) error {
	r.read = t
	return nil
}

func (r *transferRecorder) SetWriteDeadline(t time.Time) error {
	r.write = t
	return nil
}

func TestDeviceSync(t *testing.T) {
	dir := t.TempDir()
	s := store{dir: dir}
	if err := s.initialize(); err != nil {
		t.Fatal(err)
	}
	if err := os.Mkdir(filepath.Join(dir, "devices"), 0700); err != nil {
		t.Fatal(err)
	}
	file := filepath.Join(dir, "new")
	if err := s.pair("laptop", file); err != nil {
		t.Fatal(err)
	}
	if s.pair("tablet", file) == nil {
		t.Fatal("pair replaced an existing file")
	}
	key, err := os.ReadFile(file)
	if err != nil {
		t.Fatal(err)
	}
	token := strings.TrimSpace(string(key))
	t.Run("source offer", func(t *testing.T) {
		r := localRequest("GET", "/source.zip", nil)
		r.Header.Set("Authorization", "Bearer "+token)
		w := httptest.NewRecorder()
		s.ServeHTTP(w, r)
		if w.Code != 200 || !strings.Contains(w.Header().Get("Link"), "/source.zip") {
			t.Fatal("missing source offer")
		}
		z, err := zip.NewReader(bytes.NewReader(w.Body.Bytes()), int64(w.Body.Len()))
		if err != nil {
			t.Fatal(err)
		}
		if len(z.File) != 10 {
			t.Fatal("unexpected set of build inputs")
		}
		inputs, err := filepath.Glob("*.go")
		if err != nil {
			t.Fatal(err)
		}
		for _, input := range inputs {
			if !strings.HasSuffix(input, "_test.go") {
				if _, err := z.Open(input); err != nil {
					t.Fatalf("missing Go source %s", input)
				}
			}
		}
		for _, f := range z.File {
			want, err := os.ReadFile(f.Name)
			if err != nil {
				t.Fatal(err)
			}
			entry, err := f.Open()
			if err != nil {
				t.Fatal(err)
			}
			got, err := io.ReadAll(entry)
			entry.Close()
			if err != nil || !bytes.Equal(got, want) {
				t.Fatalf("different source for %s", f.Name)
			}
		}
	})
	if s.pair("laptop", filepath.Join(dir, "duplicate")) == nil {
		t.Fatal("duplicate device name")
	}
	req := func(method, token, body string, want int) string {
		t.Helper()
		r := localRequest(method, "/v1/diary", strings.NewReader(body))
		r.Header.Set("Authorization", "Bearer "+token)
		w := httptest.NewRecorder()
		s.ServeHTTP(w, r)
		if w.Code != want {
			t.Fatalf("expected %d, got %d", want, w.Code)
		}
		return w.Body.String()
	}
	req("GET", "", "", 401)
	// Only authenticated, large, in-limit uploads get extra time. A
	// truncated body still fails without replacing the stored diary.
	for _, c := range []struct {
		length int64
		auth   bool
		extra  bool
		code   int
	}{
		{limit, false, false, 401},
		{2 << 20, true, false, 400},
		{limit + 1, true, false, 413},
		{limit, true, true, 400},
	} {
		r := localRequest("PUT", "/v1/diary", strings.NewReader("{"))
		r.ContentLength = c.length
		if c.auth {
			r.Header.Set("Authorization", "Bearer "+token)
		}
		w := &transferRecorder{ResponseRecorder: httptest.NewRecorder()}
		s.ServeHTTP(w, r)
		if w.Code != c.code || w.read.IsZero() == c.extra || w.write.IsZero() == c.extra {
			t.Fatalf("unexpected response or deadline for %d bytes, status %d", c.length, w.Code)
		}
		if c.extra && (time.Until(w.read) < 180*time.Second || w.write.Sub(w.read) != 15*time.Second) {
			t.Fatal("large snapshots need time for both the upload and acknowledgment")
		}
	}
	download := func(encoding, tag string) *httptest.ResponseRecorder {
		r := localRequest("GET", "/v1/diary", nil)
		r.Header.Set("Authorization", "Bearer "+token)
		r.Header.Set("If-None-Match", tag)
		r.Header.Set("Accept-Encoding", encoding)
		w := httptest.NewRecorder()
		s.ServeHTTP(w, r)
		return w
	}
	plain := download("gzip;q=0, identity", "")
	tag := plain.Header().Get("ETag")
	if plain.Header().Get("Content-Encoding") != "" || tag == "" {
		t.Fatal("expected identity encoding with a validator")
	}
	if hit := download("gzip", tag); hit.Code != 304 || hit.Body.Len() != 0 {
		t.Fatal("conditional download sent an unchanged diary")
	}
	compressed := download("br, gzip;q=0.5", "")
	z, err := gzip.NewReader(compressed.Body)
	if err != nil {
		t.Fatal(err)
	}
	raw, err := io.ReadAll(z)
	if err != nil || z.Close() != nil || string(raw) != plain.Body.String() ||
		compressed.Header().Get("ETag") != tag || compressed.Header().Get("Content-Encoding") != "gzip" {
		t.Fatal("compressed response did not match identity response")
	}
	initial, err := decode([]byte(req("GET", token, "", 200)))
	if err != nil || initial.Revision != 0 || len(initial.Records) != 0 {
		t.Fatal("initial diary")
	}
	initial.Records["note/2026-10-21"] = json.RawMessage(`{"text":"sample"}`)
	b, _ := json.Marshal(initial)
	req("PUT", token, string(b), 200)
	if changed := download("", tag); changed.Code != 200 || changed.Header().Get("ETag") == tag {
		t.Fatal("missed a new revision")
	}
	req("PUT", token, string(b), 409)
	req("PUT", token, "{}", 400)
	req("PUT", token, string(b)+"{}", 400)
	reloaded := store{dir: dir}
	if err := reloaded.initialize(); err != nil {
		t.Fatal(err)
	}
	saved, err := reloaded.load()
	if err != nil || saved.DiaryID != initial.DiaryID || saved.Revision != 1 || len(saved.Records) != 1 {
		t.Fatal("invalid persisted revision")
	}
	restore := store{dir: t.TempDir()}
	data, _ := json.Marshal(saved)
	if err := restore.restore(data); err != nil {
		t.Fatal(err)
	}
	fresh, err := restore.load()
	if err != nil || fresh.DiaryID == saved.DiaryID || fresh.Revision != 0 || len(fresh.Records) != 1 {
		t.Fatal("restore must fork history and preserve the diary")
	}
	if restore.restore(data) == nil {
		t.Fatal("restore replaced an existing diary")
	}
	initial.Revision = 1
	initial.DiaryID = "00000000-0000-0000-0000-000000000000"
	wrong, _ := json.Marshal(initial)
	req("PUT", token, string(wrong), 409)
	saved.Records, saved.History = map[string]json.RawMessage{}, nil
	empty, _ := json.Marshal(saved)
	req("PUT", token, string(empty), 200)
	if err = s.devices("laptop"); err != nil {
		t.Fatal(err)
	}
	req("GET", token, "", 401)
	req("PUT", token, string(empty), 401)
}

func TestBackupNeedsSyncedRecords(t *testing.T) {
	s := store{dir: t.TempDir()}
	file := filepath.Join(t.TempDir(), "backup.json")
	refused := func(reason string) {
		t.Helper()
		if err := s.backup(file); err == nil || !strings.Contains(err.Error(), "full backup") {
			t.Fatalf("%s must point to a full backup, got %v", reason, err)
		}
		if _, err := os.Stat(file); !os.IsNotExist(err) {
			t.Fatalf("%s left a file that looks like a backup", reason)
		}
	}
	refused("a missing store")
	if err := s.initialize(); err != nil {
		t.Fatal(err)
	}
	refused("an empty store")
	v, err := s.load()
	if err != nil {
		t.Fatal(err)
	}
	v.Records["note/2031-06-11"] = json.RawMessage(`{"note":"sample"}`)
	data, err := json.Marshal(v)
	if err != nil {
		t.Fatal(err)
	}
	if err := s.save(data); err != nil {
		t.Fatal(err)
	}
	if err := s.backup(file); err != nil {
		t.Fatal(err)
	}
	saved, err := os.ReadFile(file)
	if err != nil || !bytes.Equal(saved, data) {
		t.Fatal("the backup must match the stored records")
	}
	if s.backup(file) == nil {
		t.Fatal("backup replaced an existing file")
	}
}

func TestBadSnapshot(t *testing.T) {
	for _, example := range []string{`null`, `{"revision":0,"records":{}}`, `{"diary_id":"00000000-0000-0000-0000-000000000000","records":{}}`, `{"diary_id":"00000000-0000-0000-0000-000000000000","revision":0,"records":{"a":null}}`} {
		if _, err := decode([]byte(example)); err == nil {
			t.Error("accepted invalid input")
		}
	}
}

type stalledDownload struct {
	*httptest.ResponseRecorder
	started chan struct{}
	resume  chan struct{}
}

func (w *stalledDownload) Write(p []byte) (int, error) {
	select {
	case <-w.started:
	default:
		close(w.started)
	}
	<-w.resume
	return w.ResponseRecorder.Write(p)
}

func TestStalledDownloadDoesNotBlockWriters(t *testing.T) {
	s := store{dir: t.TempDir()}
	if err := s.initialize(); err != nil {
		t.Fatal(err)
	}
	if err := os.Mkdir(filepath.Join(s.dir, "devices"), 0700); err != nil {
		t.Fatal(err)
	}
	request := func(name, method, body string) *http.Request {
		t.Helper()
		path := filepath.Join(s.dir, name)
		if err := s.pair(name, path); err != nil {
			t.Fatal(err)
		}
		key, err := os.ReadFile(path)
		if err != nil {
			t.Fatal(err)
		}
		r := localRequest(method, "/v1/diary", strings.NewReader(body))
		r.Header.Set("Authorization", "Bearer "+strings.TrimSpace(string(key)))
		return r
	}
	initial, err := s.load()
	if err != nil {
		t.Fatal(err)
	}
	data, err := json.Marshal(initial)
	if err != nil {
		t.Fatal(err)
	}
	get := request("reader", "GET", "")
	first := request("first", "PUT", string(data))
	second := request("second", "PUT", string(data))
	w := &stalledDownload{httptest.NewRecorder(), make(chan struct{}), make(chan struct{})}
	done := make(chan struct{})
	go func() {
		defer close(done)
		s.ServeHTTP(w, get)
	}()
	select {
	case <-w.started:
	case <-done:
		t.Fatal("download returned without a body")
	}
	results := make(chan int, 2)
	for _, put := range []*http.Request{first, second} {
		go func() {
			recorder := httptest.NewRecorder()
			s.ServeHTTP(recorder, put)
			results <- recorder.Code
		}()
	}
	timer := time.AfterFunc(10*time.Second, func() {
		t.Error("a slow download held up the next upload")
		close(w.resume)
	})
	counts := make(map[int]int)
	for range 2 {
		counts[<-results]++
	}
	if timer.Stop() {
		close(w.resume)
	}
	<-done
	old, err := decode(w.Body.Bytes())
	if err != nil || old.Revision != 0 || counts[200] != 1 || counts[409] != 1 {
		t.Fatalf("expected one winning revision and a stable download, got %v", counts)
	}
}

func TestRevisionLimitLeavesReadableSnapshot(t *testing.T) {
	s := store{dir: t.TempDir()}
	if err := s.initialize(); err != nil {
		t.Fatal(err)
	}
	if err := os.Mkdir(filepath.Join(s.dir, "devices"), 0700); err != nil {
		t.Fatal(err)
	}
	v, err := s.load()
	if err != nil {
		t.Fatal(err)
	}
	v.Revision = ^uint64(0) - 1
	b, err := json.Marshal(v)
	if err != nil {
		t.Fatal(err)
	}
	if err := s.save(b); err != nil {
		t.Fatal(err)
	}
	r := localRequest("PUT", "/v1/diary", strings.NewReader(string(b)))
	key := strings.Repeat("a", 64)
	if err := exclusive(s.authFile(key), []byte("reader")); err != nil {
		t.Fatal(err)
	}
	r.Header.Set("Authorization", "Bearer "+key)
	w := httptest.NewRecorder()
	s.ServeHTTP(w, r)
	current, err := s.load()
	if w.Code != 409 || err != nil || current.Revision != v.Revision {
		t.Fatal("revision exhausted, previous snapshot must remain readable")
	}
}

// An open diary and one paired device, for tests that need nothing more.
func pairedStore(t *testing.T) (*store, string) {
	t.Helper()
	s := &store{dir: t.TempDir()}
	if err := s.initialize(); err != nil {
		t.Fatal(err)
	}
	if err := os.Mkdir(filepath.Join(s.dir, "devices"), 0700); err != nil {
		t.Fatal(err)
	}
	key := strings.Repeat("b", 64)
	if err := exclusive(s.authFile(key), []byte("tester")); err != nil {
		t.Fatal(err)
	}
	return s, key
}

func TestSavedTagIsOptInAckMetadataOnly(t *testing.T) {
	s, key := pairedStore(t)
	first, err := s.load()
	if err != nil {
		t.Fatal(err)
	}
	for i, preference := range []string{"", "unknown", "etag"} {
		first.Revision = uint64(i)
		if i > 0 {
			first.Schema = 1
		}
		body, err := json.Marshal(first)
		if err != nil {
			t.Fatal(err)
		}
		put := localRequest("PUT", "/v1/diary", bytes.NewReader(body))
		put.Header.Set("Authorization", "Bearer "+key)
		if preference != "" {
			put.Header.Set("Nutriterm-Ack", preference)
		}
		saved := httptest.NewRecorder()
		s.ServeHTTP(saved, put)
		if saved.Code != 200 || saved.Header().Get("ETag") != "" || saved.Header().Get("Last-Modified") != "" {
			t.Fatal("the transformed PUT must succeed without returning a validator header")
		}
		var ack map[string]any
		if err := json.Unmarshal(saved.Body.Bytes(), &ack); err != nil {
			t.Fatal(err)
		}
		if ack["diary_id"] != first.DiaryID || ack["revision"] != float64(i+1) {
			t.Fatal("incorrect upload acknowledgement")
		}
		if preference != "etag" {
			if len(ack) != 2 {
				t.Fatal("legacy clients require the original two-field acknowledgement")
			}
			continue
		}
		tag, _ := ack["etag"].(string)
		get := localRequest("GET", "/v1/diary", nil)
		get.Header.Set("Authorization", "Bearer "+key)
		get.Header.Set("If-None-Match", tag)
		hit := httptest.NewRecorder()
		s.ServeHTTP(hit, get)
		if tag == "" || hit.Code != 304 || hit.Header().Get("ETag") != tag || hit.Body.Len() != 0 {
			t.Fatal("the acknowledged tag must validate the exact saved revision on GET")
		}
	}
}

func TestSchemaIsKeptAndNeverLowered(t *testing.T) {
	s, key := pairedStore(t)
	send := func(method, body, tag string) *httptest.ResponseRecorder {
		r := localRequest(method, "/v1/diary", strings.NewReader(body))
		r.Header.Set("Authorization", "Bearer "+key)
		r.Header.Set("If-None-Match", tag)
		w := httptest.NewRecorder()
		s.ServeHTTP(w, r)
		return w
	}
	first, err := s.load()
	if err != nil {
		t.Fatal(err)
	}
	body := func(revision int, schema string) string {
		return fmt.Sprintf(`{"diary_id":%q,"revision":%d%s,"records":{"note/2031-06-11":{"note":"sample"}}}`,
			first.DiaryID, revision, schema)
	}
	for _, bad := range []string{`,"schema":0`, `,"schema":-1`, `,"schema":"2"`, `,"schema":4294967296`, `,"format":2`} {
		if w := send("PUT", body(0, bad), ""); w.Code != 400 {
			t.Fatalf("expected 400 for %s, got %d", bad, w.Code)
		}
	}
	// Earlier clients refuse a field they don't know. Don't add one for them.
	if w := send("PUT", body(0, ""), ""); w.Code != 200 {
		t.Fatalf("a diary without a schema was refused, status %d", w.Code)
	}
	if w := send("GET", "", ""); strings.Contains(w.Body.String(), "schema") {
		t.Fatal("added a schema to an earlier diary")
	}
	// The server only stores the number, so it accepts later formats.
	saved := send("PUT", body(1, `,"schema":7`), "")
	if saved.Code != 200 {
		t.Fatalf("a versioned diary was refused, status %d", saved.Code)
	}
	if saved.Header().Get("ETag") != "" {
		t.Fatal("a transformed PUT must not return an HTTP validator")
	}
	for _, older := range []string{"", `,"schema":6`} {
		if w := send("PUT", body(2, older), ""); w.Code != 409 || w.Header().Get("ETag") != "" {
			t.Fatalf("replaced a newer format, status %d", w.Code)
		}
	}
	current, err := s.load()
	if err != nil || current.Schema != 7 || current.Revision != 2 {
		t.Fatal("expected the accepted revision and its schema")
	}
	data, err := json.Marshal(current)
	if err != nil {
		t.Fatal(err)
	}
	recovered := store{dir: t.TempDir()}
	if err := recovered.restore(data); err != nil {
		t.Fatal(err)
	}
	if v, err := recovered.load(); err != nil || v.Schema != 7 || v.DiaryID == current.DiaryID {
		t.Fatal("a restored diary must keep its schema")
	}
}

func TestOnlyOversizedUploadsAreTooLarge(t *testing.T) {
	s, key := pairedStore(t)
	server := httptest.NewUnstartedServer(s)
	server.Config.ReadTimeout = 300 * time.Millisecond
	server.Start()
	defer server.Close()
	before, err := s.load()
	if err != nil {
		t.Fatal(err)
	}
	conn, err := net.Dial("tcp", server.Listener.Addr().String())
	if err != nil {
		t.Fatal(err)
	}
	defer conn.Close()
	// The sender stalls partway through a body it promised to finish.
	fmt.Fprintf(conn, "PUT /v1/diary HTTP/1.1\r\nHost: test\r\nAuthorization: Bearer %s\r\nContent-Length: 500\r\n\r\n{", key)
	if err := conn.SetReadDeadline(time.Now().Add(20 * time.Second)); err != nil {
		t.Fatal(err)
	}
	stalled, err := http.ReadResponse(bufio.NewReader(conn), nil)
	if err != nil {
		t.Fatal(err)
	}
	stalled.Body.Close()
	if stalled.StatusCode != 408 {
		t.Fatalf("a stalled upload must time out, got %d", stalled.StatusCode)
	}
	// A length isn't always declared, so the body itself has to be limited.
	r := localRequest("PUT", "/v1/diary", io.LimitReader(endless{}, limit+1))
	r.ContentLength = -1
	r.Header.Set("Authorization", "Bearer "+key)
	w := httptest.NewRecorder()
	s.ServeHTTP(w, r)
	if w.Code != 413 {
		t.Fatalf("expected 413 for an oversized upload, got %d", w.Code)
	}
	after, err := s.load()
	if err != nil || after.Revision != before.Revision || len(after.Records) != 0 {
		t.Fatal("a refused upload changed the diary")
	}
}

type endless struct{}

func (endless) Read(p []byte) (int, error) {
	for i := range p {
		p[i] = ' '
	}
	return len(p), nil
}
