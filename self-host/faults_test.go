package main

import (
	"bufio"
	"bytes"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"strings"
	"syscall"
	"testing"
	"time"
)

// test_faults.py breaks the finished program the same way, with a disk that is
// really full and a server that is really killed.

// alone runs a test again in a process of its own, for one that breaks more
// than this program. go test keeps a log, and it has to grow meanwhile.
func alone(t *testing.T) bool {
	t.Helper()
	if os.Getenv("NUTRITERM_TEST_ALONE") != "" {
		return true
	}
	again := exec.Command(os.Args[0], "-test.v", "-test.run=^"+t.Name()+"$")
	again.Env = append(os.Environ(), "NUTRITERM_TEST_ALONE=1")
	said, err := again.CombinedOutput()
	if err != nil || !bytes.Contains(said, []byte("--- PASS: "+t.Name())) {
		t.Fatalf("%v\n%s", err, said)
	}
	return false
}

// full makes every file stop growing at this size, as a full disk does.
func full(t *testing.T, size uint64) (room func()) {
	t.Helper()
	var before syscall.Rlimit
	if err := syscall.Getrlimit(syscall.RLIMIT_FSIZE, &before); err != nil {
		t.Fatal(err)
	}
	small := before
	small.Cur = size
	if err := syscall.Setrlimit(syscall.RLIMIT_FSIZE, &small); err != nil {
		t.Fatal(err)
	}
	room = func() {
		if err := syscall.Setrlimit(syscall.RLIMIT_FSIZE, &before); err != nil {
			t.Fatal(err)
		}
	}
	t.Cleanup(room)
	return room
}

func names(t *testing.T, dir string) []string {
	t.Helper()
	entries, err := os.ReadDir(dir)
	if err != nil {
		t.Fatal(err)
	}
	var found []string
	for _, entry := range entries {
		found = append(found, entry.Name())
	}
	return found
}

// command runs one command of the program on this data folder.
func command(t *testing.T, dir string, args ...string) error {
	t.Helper()
	t.Setenv("NUTRITERM_SYNC_DATA", dir)
	return run(args)
}

// serve starts the program on a free port. It runs until the tests end.
func serve(t *testing.T, dir string) string {
	t.Helper()
	port, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	address := port.Addr().String()
	port.Close()
	t.Setenv("NUTRITERM_SYNC_LISTEN", address)
	t.Setenv("NUTRITERM_SYNC_DATA", dir)
	ended := make(chan error, 1)
	go func() { ended <- run([]string{"serve"}) }()
	for range 1000 {
		select {
		case err := <-ended:
			t.Fatalf("the server ended: %v", err)
		case <-time.After(10 * time.Millisecond):
		}
		if r, err := http.Get("http://" + address + "/healthz"); err == nil {
			r.Body.Close()
			if r.StatusCode == 204 {
				return address
			}
		}
	}
	t.Fatal("the server did not start")
	return ""
}

func TestFileThatDoesNotFitLeavesNothing(t *testing.T) {
	if !alone(t) {
		return
	}
	s, a := paired(t)
	a.put(200, edit(a.ids(), id(1), strings.Repeat("a", 9000)))
	before, listed := stored(t, s), names(t, s.dir)
	backup := filepath.Join(s.dir, "nutriterm-diary.backup.json")
	room := full(t, 4096)
	if s.backup(backup) == nil {
		t.Fatal("this test needs a backup that doesn't fit")
	}
	a.put(500, edit(a.ids(), id(2), strings.Repeat("b", 9000)))
	// The day's copy of the last good diary comes before the save.
	const copies = "automatic-backups"
	left := slices.DeleteFunc(names(t, s.dir), func(name string) bool { return name == copies })
	if !bytes.Equal(stored(t, s), before) || !slices.Equal(left, listed) {
		t.Fatalf("expected the diary and nothing else, got %v", left)
	}
	kept, _ := filepath.Glob(filepath.Join(s.dir, copies, "*"))
	for _, name := range kept {
		if b, err := os.ReadFile(name); err != nil || !bytes.Equal(b, before) {
			t.Fatalf("%s must be the whole diary: %v", name, err)
		}
	}
	room()
	a.put(200, edit(a.ids(), id(2), strings.Repeat("c", 9000)))
	if err := s.backup(backup); err != nil {
		t.Fatalf("the same name must work once there is room: %v", err)
	}
}

func TestFirstStartWithoutRoomCanStartLater(t *testing.T) {
	if !alone(t) {
		return
	}
	for name, begin := range map[string]func(*store) error{
		"start":   (*store).initialize,
		"restore": func(s *store) error { return s.restore([]byte(earlier)) },
	} {
		s := &store{dir: t.TempDir()}
		room := full(t, 20)
		if begin(s) == nil {
			t.Fatalf("%s: this test needs a disk without room", name)
		}
		if left := names(t, s.dir); len(left) != 0 {
			t.Fatalf("%s: left %v behind", name, left)
		}
		room()
		if err := begin(s); err != nil {
			t.Fatalf("%s: %v", name, err)
		}
		if _, err := s.load(); err != nil {
			t.Fatalf("%s: %v", name, err)
		}
	}
}

func TestKeyWithoutRoomCanBePairedLater(t *testing.T) {
	if !alone(t) {
		return
	}
	s, _ := paired(t)
	file, listed := filepath.Join(t.TempDir(), "phone.token"), names(t, filepath.Join(s.dir, "devices"))
	room := full(t, 20)
	if s.pair("phone", file) == nil {
		t.Fatal("this test needs a disk without room")
	}
	if _, err := os.Stat(file); !os.IsNotExist(err) {
		t.Fatal("left part of a key")
	}
	room()
	if err := s.pair("phone", file); err != nil {
		t.Fatal(err)
	}
	// The name is taken, so this key would never open anything.
	other := filepath.Join(t.TempDir(), "other.token")
	if s.pair("phone", other) == nil {
		t.Fatal("paired two devices under one name")
	}
	if _, err := os.Stat(other); !os.IsNotExist(err) {
		t.Fatal("left a key that opens nothing")
	}
	if now := names(t, filepath.Join(s.dir, "devices")); len(now) != len(listed)+1 {
		t.Fatalf("expected one more device, got %v", now)
	}
}

func TestStartRemovesOnlyUnfinishedSaves(t *testing.T) {
	s, a := paired(t)
	a.put(200, edit(a.ids(), id(1), "kept"))
	place := func(name string) {
		t.Helper()
		if err := os.WriteFile(filepath.Join(s.dir, name), []byte("{"), 0600); err != nil {
			t.Fatal(err)
		}
	}
	for _, name := range []string{".pending-1234567", ".pending-89", ".pending-notes", ".pending-", "x.pending-1", ".pending-1.json"} {
		place(name)
	}
	if err := os.Mkdir(filepath.Join(s.dir, ".pending-7"), 0700); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink("diary.json", filepath.Join(s.dir, ".pending-8")); err != nil {
		t.Fatal(err)
	}
	address := serve(t, s.dir)
	left := names(t, s.dir)
	for _, gone := range []string{".pending-1234567", ".pending-89"} {
		if slices.Contains(left, gone) {
			t.Fatalf("%s takes space for ever", gone)
		}
	}
	for _, kept := range []string{".pending-notes", ".pending-", "x.pending-1", ".pending-1.json", ".pending-7", ".pending-8", "diary.json"} {
		if !slices.Contains(left, kept) {
			t.Fatalf("%s isn't this server's to remove", kept)
		}
	}
	// This one belongs to the server that runs. A second one must not touch it.
	place(".pending-5555")
	for _, args := range [][]string{{"serve"}, {"restore", os.DevNull}} {
		if err := command(t, s.dir, args...); err == nil || !strings.Contains(err.Error(), "already in use") {
			t.Fatalf("%v on a folder in use: %v", args, err)
		}
	}
	if !slices.Contains(names(t, s.dir), ".pending-5555") {
		t.Fatal("a second server removed a file the first one is writing")
	}
	r, err := http.Get("http://" + address + "/healthz")
	if err != nil || r.StatusCode != 204 {
		t.Fatalf("the first server must go on, got %v", err)
	}
	r.Body.Close()
}

func TestSaveIntoAFolderThatRefusesIt(t *testing.T) {
	if os.Geteuid() == 0 {
		t.Skip("root can write anywhere")
	}
	s, a := paired(t)
	a.put(200, edit(a.ids(), id(1), "kept"))
	before := stored(t, s)
	if err := os.Chmod(s.dir, 0500); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = os.Chmod(s.dir, 0700) })
	a.put(500, edit(a.ids(), id(2), "lost"))
	if !bytes.Equal(stored(t, s), before) {
		t.Fatal("a failed save changed the diary")
	}
	if err := os.Chmod(s.dir, 0700); err != nil {
		t.Fatal(err)
	}
	a.put(200, edit(a.ids(), id(2), "saved"))
}

func TestDiaryThatOutgrowsTheLimitWhenSaved(t *testing.T) {
	s, a := paired(t)
	v := edit(a.ids(), id(1), "")
	room := limit - len(marshal(t, v)) - 10
	v = edit(a.ids(), id(1), strings.Repeat("a", room))
	// It fits as sent, but saving writes "<" as six characters.
	body := bytes.Replace(marshal(t, v), []byte("aaaa"), []byte("<<<<"), 1)
	if len(body) > limit {
		t.Fatal("this test needs an upload within the limit")
	}
	if w := a.send("PUT", body); w.Code != 413 {
		t.Fatalf("expected 413, got %d", w.Code)
	}
	if now := a.ids(); now.Revision != 0 || len(names(t, s.dir)) != 2 {
		t.Fatal("a refused upload changed the folder")
	}
}

func TestDeviceRemovedDuringItsUpload(t *testing.T) {
	s, a := paired(t)
	body := marshal(t, edit(a.ids(), id(1), "sent by a lost phone"))
	before := stored(t, s)
	reader, writer := io.Pipe()
	r := localRequest("PUT", "/v1/diary", reader)
	r.Header.Set("Authorization", "Bearer "+a.key)
	w := httptest.NewRecorder()
	done := make(chan struct{})
	go func() {
		defer close(done)
		s.ServeHTTP(w, r)
	}()
	// The write returns once the server has read it, so the key was accepted.
	if _, err := writer.Write(body[:20]); err != nil {
		t.Fatal(err)
	}
	if err := command(t, s.dir, "revoke", "tester"); err != nil {
		t.Fatal(err)
	}
	if _, err := writer.Write(body[20:]); err != nil {
		t.Fatal(err)
	}
	writer.Close()
	<-done
	if w.Code != 401 || !bytes.Equal(stored(t, s), before) {
		t.Fatalf("a removed device still saved, status %d", w.Code)
	}
}

func TestDamagedDiaryIsNeverServedOrReplaced(t *testing.T) {
	history := make([]string, 1001)
	for i := range history {
		history[i] = fmt.Sprintf("%q", id(i))
	}
	with := func(field string) string { return strings.Replace(earlier, `"records"`, field+`,"records"`, 1) }
	for name, content := range map[string]string{
		"empty":            "",
		"cut off":          earlier[:20],
		"two diaries":      earlier + earlier,
		"not text":         strings.Replace(earlier, "kept", "\xff", 1),
		"a bad id":         with(`"history":["x"]`),
		"too long history": with(`"history":[` + strings.Join(history, ",") + `]`),
		"an upload":        with(`"next":"0000000000000001"`),
		"unknown field":    with(`"extra":1`),
		"too large":        earlier + strings.Repeat(" ", limit),
	} {
		s, a := paired(t)
		upload := edit(a.ids(), id(1), "x")
		path := filepath.Join(s.dir, "diary.json")
		if err := os.WriteFile(path, []byte(content), 0600); err != nil {
			t.Fatal(err)
		}
		for _, headers := range [][]string{nil, {"Nutriterm-History", "ids"}} {
			if w := a.send("GET", nil, headers...); w.Code != 500 || w.Body.Len() != 0 {
				t.Fatalf("%s: download answered %d", name, w.Code)
			}
		}
		a.put(500, upload)
		if err := command(t, s.dir, "serve"); err == nil || !strings.Contains(err.Error(), "diary.json") {
			t.Fatalf("%s: the reason must name the file, got %v", name, err)
		}
		copied := filepath.Join(t.TempDir(), "copy.json")
		if s.backup(copied) == nil {
			t.Fatalf("%s: saved a damaged diary as a backup", name)
		}
		if _, err := os.Stat(copied); !os.IsNotExist(err) {
			t.Fatalf("%s: left a file that looks like a backup", name)
		}
		if now := stored(t, s); string(now) != content {
			t.Fatalf("%s: the damaged file must stay for its owner", name)
		}
		fresh := t.TempDir()
		if command(t, fresh, "restore", path) == nil {
			t.Fatalf("%s: restored a damaged file", name)
		}
		if slices.Contains(names(t, fresh), "diary.json") {
			t.Fatalf("%s: a failed restore made a diary", name)
		}
	}
	s, a := paired(t)
	upload := edit(a.ids(), id(1), "x")
	if err := os.Remove(filepath.Join(s.dir, "diary.json")); err != nil {
		t.Fatal(err)
	}
	if w := a.send("GET", nil); w.Code != 500 {
		t.Fatalf("a missing diary answered %d", w.Code)
	}
	a.put(500, upload)
}

func TestDamagedDeviceFileOpensNothing(t *testing.T) {
	s, a := paired(t)
	path := s.authFile(a.key)
	for _, content := range []string{"", "two words", "name\n"} {
		if err := os.WriteFile(path, []byte(content), 0600); err != nil {
			t.Fatal(err)
		}
		if w := a.send("GET", nil); w.Code != 401 {
			t.Fatalf("a device named %q got %d", content, w.Code)
		}
	}
}

func TestStart(t *testing.T) {
	dir := filepath.Join(t.TempDir(), "new", "data")
	address := serve(t, dir)
	s := &store{dir: dir}
	if v, err := s.load(); err != nil || v.Revision != 0 || len(v.Records) != 0 {
		t.Fatalf("expected an empty diary, got %v", err)
	}
	for _, folder := range []string{dir, filepath.Join(dir, "devices")} {
		if info, err := os.Stat(folder); err != nil || info.Mode().Perm() != 0700 {
			t.Fatalf("%s must be private", folder)
		}
	}
	for _, name := range []string{"diary.json", "serve.lock"} {
		if info, err := os.Stat(filepath.Join(dir, name)); err != nil || info.Mode().Perm() != 0600 {
			t.Fatalf("%s must be private", name)
		}
	}
	key := filepath.Join(t.TempDir(), "laptop.token")
	if err := command(t, dir, "pair", "laptop", key); err != nil {
		t.Fatal(err)
	}
	token, err := os.ReadFile(key)
	if err != nil {
		t.Fatal(err)
	}
	get := func(path, token string) int {
		t.Helper()
		r, err := http.NewRequest("GET", "http://"+address+path, nil)
		if err != nil {
			t.Fatal(err)
		}
		r.Header.Set("Authorization", "Bearer "+token)
		reply, err := http.DefaultClient.Do(r)
		if err != nil {
			t.Fatal(err)
		}
		reply.Body.Close()
		return reply.StatusCode
	}
	good := strings.TrimSpace(string(token))
	for _, c := range []struct {
		path, token string
		want        int
	}{
		{"/v1/diary", good, 200},
		{"/v1/diary", strings.Repeat("0", 64), 401},
		{"/v1/diary", "", 401},
		{"/v1/diary?key=" + good, good, 404},
		{"/diary.json", good, 404},
		{"/healthz", "", 204},
	} {
		if got := get(c.path, c.token); got != c.want {
			t.Fatalf("expected %d, got %d for %s", c.want, got, strings.Split(c.path, "?")[0])
		}
	}
	r := localRequest("DELETE", "/v1/diary", nil)
	r.Header.Set("Authorization", "Bearer "+good)
	w := httptest.NewRecorder()
	s.ServeHTTP(w, r)
	if w.Code != 405 || w.Header().Get("Allow") != "GET, PUT" {
		t.Fatalf("expected 405, got %d", w.Code)
	}
}

func TestCommands(t *testing.T) {
	dir := t.TempDir()
	if err := os.Mkdir(filepath.Join(dir, "devices"), 0700); err != nil {
		t.Fatal(err)
	}
	// The Docker script makes the key inside, copies it out, then registers it.
	file := "nutriterm-AbC-phone.token"
	for _, args := range [][]string{{"prepare", file}, {"register", "phone", file}, {"collected", file}} {
		if err := command(t, dir, args...); err != nil {
			t.Fatalf("%v: %v", args, err)
		}
	}
	if slices.Contains(names(t, dir), file) {
		t.Fatal("the delivered key must not stay here")
	}
	if err := command(t, dir, "pair", "laptop", filepath.Join(t.TempDir(), "k")); err != nil {
		t.Fatal(err)
	}
	printed := func(args ...string) string {
		t.Helper()
		out, err := os.Create(filepath.Join(t.TempDir(), "out"))
		if err != nil {
			t.Fatal(err)
		}
		defer out.Close()
		screen := os.Stdout
		os.Stdout = out
		err = command(t, dir, args...)
		os.Stdout = screen
		if err != nil {
			t.Fatal(err)
		}
		text, err := os.ReadFile(out.Name())
		if err != nil {
			t.Fatal(err)
		}
		return string(text)
	}
	if got := strings.Fields(printed("devices")); len(got) != 2 || !slices.Contains(got, "phone") || !slices.Contains(got, "laptop") {
		t.Fatalf("expected both devices, got %v", got)
	}
	if err := command(t, dir, "revoke", "phone"); err != nil {
		t.Fatal(err)
	}
	if got := printed("devices"); got != "laptop\n" {
		t.Fatalf("expected the other device alone, got %q", got)
	}
	// A backup file restores from its name or from standard input, once.
	source := filepath.Join(t.TempDir(), "earlier.json")
	if err := os.WriteFile(source, []byte(earlier), 0600); err != nil {
		t.Fatal(err)
	}
	if err := command(t, dir, "restore", source); err != nil {
		t.Fatal(err)
	}
	if err := command(t, dir, "restore", source); !errors.Is(err, os.ErrExist) {
		t.Fatalf("a restore never replaces a diary, got %v", err)
	}
	saved := filepath.Join(t.TempDir(), "saved.json")
	if err := command(t, dir, "backup", saved); err != nil {
		t.Fatal(err)
	}
	input, err := os.Open(saved)
	if err != nil {
		t.Fatal(err)
	}
	defer input.Close()
	keyboard, other := os.Stdin, t.TempDir()
	os.Stdin = input
	err = command(t, other, "restore", "-")
	os.Stdin = keyboard
	if err != nil {
		t.Fatal(err)
	}
	if v, err := (&store{dir: other}).load(); err != nil || string(v.Records["note/2031-06-10"]) != `{"note":"kept"}` {
		t.Fatalf("expected the saved records, got %v", err)
	}
	outside := filepath.Join(t.TempDir(), "nutriterm-diary")
	for _, args := range [][]string{
		{}, {"serve", "now"}, {"pair", "laptop"}, {"unknown"},
		{"pair", "two words", outside},
		{"pair", "laptop", outside},
		{"revoke", "nobody"},
		{"revoke", "two words"},
		{"prepare", "../nutriterm-x"},
		{"prepare", "nutriterm-../../x"},
		{"prepare", "diary.json"},
		{"register", "tablet", "nutriterm-missing"},
		{"register", "tablet", "../nutriterm-x"},
		{"collected", "diary.json"},
		{"collected", "nutriterm-../diary.json"},
		{"restore", filepath.Join(dir, "missing")},
		{"backup", source},
	} {
		if command(t, dir, args...) == nil {
			t.Fatalf("expected a refusal from %q", args)
		}
	}
	if _, err := os.Stat(outside); !os.IsNotExist(err) {
		t.Fatal("a refused device left a key behind")
	}
	if kept, err := os.ReadFile(source); err != nil || string(kept) != earlier {
		t.Fatal("a backup replaced a file")
	}
}

// Four requests run at once. More wait for their turn instead of the memory.
func TestFifthRequestIsAskedToWait(t *testing.T) {
	s, a := paired(t)
	busy := app{t, newServer("", s).Handler, a.key}
	body := marshal(t, edit(a.ids(), id(1), "slow"))
	type stalled struct {
		body *io.PipeWriter
		code chan int
	}
	var uploads []stalled
	for range 4 {
		reader, writer := io.Pipe()
		u := stalled{writer, make(chan int, 1)}
		r := localRequest("PUT", "/v1/diary", reader)
		r.Header.Set("Authorization", "Bearer "+a.key)
		go func() {
			w := httptest.NewRecorder()
			busy.server.ServeHTTP(w, r)
			u.code <- w.Code
		}()
		if _, err := writer.Write(body[:1]); err != nil {
			t.Fatal(err)
		}
		uploads = append(uploads, u)
	}
	for _, method := range []string{"GET", "PUT"} {
		if w := busy.send(method, body); w.Code != 503 || w.Header().Get("Retry-After") != "2" {
			t.Fatalf("expected 503 while four uploads run, got %d", w.Code)
		}
	}
	finish := func(u stalled, want int) {
		t.Helper()
		if _, err := u.body.Write(body[1:]); err != nil {
			t.Fatal(err)
		}
		u.body.Close()
		if got := <-u.code; got != want {
			t.Fatalf("expected %d, got %d", want, got)
		}
	}
	finish(uploads[0], 200)
	if v := busy.ids(); v.Revision != 1 {
		t.Fatal("expected the upload that finished")
	}
	for _, late := range uploads[1:] {
		finish(late, 409)
	}
}

func TestSlowUploadArrivesAndHoldsUpNobody(t *testing.T) {
	s, a := paired(t)
	server := httptest.NewServer(newServer("", s).Handler)
	defer server.Close()
	body := marshal(t, edit(a.ids(), id(1), strings.Repeat("slow ", 200)))
	connect := func() net.Conn {
		t.Helper()
		c, err := net.Dial("tcp", server.Listener.Addr().String())
		if err != nil {
			t.Fatal(err)
		}
		t.Cleanup(func() { c.Close() })
		if err := c.SetDeadline(time.Now().Add(20 * time.Second)); err != nil {
			t.Fatal(err)
		}
		fmt.Fprintf(c, "PUT /v1/diary HTTP/1.1\r\nHost: test\r\nAuthorization: Bearer %s\r\nContent-Length: %d\r\n\r\n", a.key, len(body))
		return c
	}
	slow, gone := connect(), connect()
	if _, err := gone.Write(body[:len(body)/2]); err != nil {
		t.Fatal(err)
	}
	gone.Close()
	for start := 0; start < len(body); start += 100 {
		if _, err := slow.Write(body[start:min(start+100, len(body))]); err != nil {
			t.Fatal(err)
		}
		time.Sleep(10 * time.Millisecond)
		if start == 500 {
			a.ids()
		}
	}
	reply, err := http.ReadResponse(bufio.NewReader(slow), nil)
	if err != nil {
		t.Fatal(err)
	}
	reply.Body.Close()
	if now := a.ids(); reply.StatusCode != 200 || now.Revision != 1 || !slices.Equal(now.History, []string{id(1)}) {
		t.Fatalf("a slow upload must arrive whole, got %d", reply.StatusCode)
	}
}
