package main

import (
	"bytes"
	"compress/gzip"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"reflect"
	"regexp"
	"slices"
	"strings"
	"testing"
	"time"
)

// These speak to the server as an app does, over HTTP with its own JSON.
type diary struct {
	DiaryID  string                     `json:"diary_id"`
	Revision uint64                     `json:"revision"`
	Schema   uint32                     `json:"schema,omitempty"`
	Parent   string                     `json:"parent,omitempty"`
	Next     string                     `json:"next,omitempty"`
	History  []string                   `json:"history,omitempty"`
	Records  map[string]json.RawMessage `json:"records"`
}

type app struct {
	*testing.T
	server http.Handler
	key    string
}

func (a app) send(method string, body []byte, headers ...string) *httptest.ResponseRecorder {
	a.Helper()
	r := localRequest(method, "/v1/diary", bytes.NewReader(body))
	r.Header.Set("Authorization", "Bearer "+a.key)
	for i := 0; i < len(headers); i += 2 {
		r.Header.Add(headers[i], headers[i+1])
	}
	w := httptest.NewRecorder()
	a.server.ServeHTTP(w, r)
	return w
}

func (a app) get(headers ...string) (diary, *httptest.ResponseRecorder) {
	a.Helper()
	w := a.send("GET", nil, headers...)
	var v diary
	if w.Code != 200 {
		a.Fatalf("download refused with %d", w.Code)
	}
	if err := json.Unmarshal(w.Body.Bytes(), &v); err != nil {
		a.Fatal(err)
	}
	return v, w
}

func (a app) ids() diary {
	a.Helper()
	v, _ := a.get("Nutriterm-History", "ids")
	return v
}

func (a app) put(want int, v diary, headers ...string) []byte {
	a.Helper()
	body := marshal(a.T, v)
	if w := a.send("PUT", body, headers...); w.Code != want {
		a.Fatalf("expected %d, got %d", want, w.Code)
	}
	return body
}

// edit makes the upload that follows a downloaded diary.
func edit(v diary, next, note string) diary {
	v.Parent, v.Next = "", next
	if n := len(v.History); n > 0 {
		v.Parent = v.History[n-1]
	}
	v.History, v.Schema = nil, 3
	v.Records = map[string]json.RawMessage{"note/2031-06-11": json.RawMessage(fmt.Sprintf(`{"note":%q}`, note))}
	return v
}

func marshal(t *testing.T, v any) []byte {
	t.Helper()
	b, err := json.Marshal(v)
	if err != nil {
		t.Fatal(err)
	}
	return b
}

func id(n int) string { return fmt.Sprintf("%016x", n) }

func paired(t *testing.T) (*store, app) {
	t.Helper()
	s, key := pairedStore(t)
	return s, app{t, s, key}
}

func stored(t *testing.T, s *store) []byte {
	t.Helper()
	b, err := os.ReadFile(filepath.Join(s.dir, "diary.json"))
	if err != nil {
		t.Fatal(err)
	}
	return b
}

// The file a server from before revision ids leaves behind, byte for byte.
const earlier = `{"diary_id":"3b1c4f2e-90ab-4cde-8f01-23456789abcd","revision":7,"schema":2,"records":{"note/2031-06-10":{"note":"kept"}}}`

func TestUploadsNameTheRevisionTheyFollow(t *testing.T) {
	s, a := paired(t)
	first, reply := a.get("Nutriterm-History", "ids")
	if !strings.Contains(reply.Body.String(), `"history":[]`) {
		t.Fatal("an empty history must be there, or the server looks like an older one")
	}
	a.put(200, edit(first, id(1), "one"))
	second := a.ids()
	a.put(200, edit(second, id(2), "two"))
	third := a.ids()
	if third.Revision != 2 || !slices.Equal(third.History, []string{id(1), id(2)}) {
		t.Fatalf("expected both ids, oldest first, got %v", third.History)
	}
	before := stored(t, s)
	other, unnamed, malformed := edit(third, id(3), "x"), edit(third, id(3), "x"), edit(third, id(3), "x")
	other.Parent, unnamed.Parent, malformed.Parent = id(9), "", "9"
	a.put(409, other)
	a.put(409, unnamed)
	a.put(400, malformed)
	for _, bad := range []string{id(1), id(2), "3", id(3) + "0", "ABCDEF0123456789", "000000000000000g"} {
		a.put(400, edit(third, bad, "x"))
	}
	claimed := edit(third, id(3), "x")
	claimed.History = []string{id(1), id(2)}
	a.put(400, claimed)
	if !bytes.Equal(stored(t, s), before) {
		t.Fatal("a refused upload changed the diary")
	}
	a.put(200, edit(third, id(3), "three"))
}

func TestDiaryFromAnEarlierServerGetsIds(t *testing.T) {
	s, a := paired(t)
	if err := s.save([]byte(earlier)); err != nil {
		t.Fatal(err)
	}
	if err := s.initialize(); err != nil {
		t.Fatal(err)
	}
	old, reply := a.get("Nutriterm-History", "ids")
	if old.Revision != 7 || string(old.Records["note/2031-06-10"]) != `{"note":"kept"}` ||
		!strings.Contains(reply.Body.String(), `"history":[]`) {
		t.Fatal("expected the same diary with an empty history")
	}
	claims := edit(old, id(1), "x")
	claims.Parent = id(9)
	a.put(409, claims)
	a.put(200, edit(old, id(1), "new"))
	if now := a.ids(); now.Revision != 8 || now.Schema != 3 || !slices.Equal(now.History, []string{id(1)}) {
		t.Fatal("the first id belongs to the first revision made here")
	}
}

// Release candidates refuse any field they don't know, so they never see one.
func TestEarlierAppKeepsSyncingAnEarlierDiary(t *testing.T) {
	s, a := paired(t)
	if err := s.save([]byte(earlier)); err != nil {
		t.Fatal(err)
	}
	known := func() diary {
		t.Helper()
		_, reply := a.get()
		var fields map[string]json.RawMessage
		if err := json.Unmarshal(reply.Body.Bytes(), &fields); err != nil {
			t.Fatal(err)
		}
		for field := range fields {
			if !slices.Contains([]string{"diary_id", "revision", "schema", "records"}, field) {
				t.Fatalf("an earlier app refuses %q", field)
			}
		}
		v, _ := a.get()
		return v
	}
	if _, reply := a.get(); reply.Body.String() != earlier {
		t.Fatal("expected the stored diary as it is")
	}
	for i := range 2 {
		v := known()
		v.Records["note/2031-06-11"] = json.RawMessage(fmt.Sprintf(`{"note":"%d"}`, i))
		a.put(200, v)
	}
	last := known()
	now := a.ids()
	if last.Revision != 9 || last.Schema != 2 || len(last.Records) != 2 || len(now.History) != 2 || now.History[0] == now.History[1] {
		t.Fatalf("each upload needs an id of its own, got %v", now.History)
	}
	for _, made := range now.History {
		if !regexp.MustCompile("^[0-9a-f]{16}$").MatchString(made) {
			t.Fatalf("not an id: %s", made)
		}
	}
	// Once another device writes the new format, the earlier app stops.
	a.put(200, edit(now, id(1), "new"))
	if v, _ := a.get(); v.Schema != 3 {
		t.Fatal("the schema tells an earlier app to update")
	}
	last.Revision = 10
	a.put(409, last)
}

// Someone puts yesterday's copy of the folder back, and another device's
// uploads bring the revision number up to where it was.
func TestOlderCopyOfTheFolderIsRecognized(t *testing.T) {
	s, a := paired(t)
	for i := range 3 {
		a.put(200, edit(a.ids(), id(1+i), "before"))
	}
	yesterday := stored(t, s)
	for i := range 2 {
		a.put(200, edit(a.ids(), id(4+i), "today"))
	}
	laptop, reply := a.get("Nutriterm-History", "ids")
	if err := s.save(yesterday); err != nil {
		t.Fatal(err)
	}
	for i := range 2 {
		a.put(200, edit(a.ids(), id(104+i), "elsewhere"))
	}
	now := a.ids()
	if now.Revision != laptop.Revision || now.DiaryID != laptop.DiaryID {
		t.Fatal("this test needs the same revision number twice")
	}
	if slices.Contains(now.History, laptop.History[4]) || !slices.Equal(now.History[:3], laptop.History[:3]) {
		t.Fatalf("the history must show where the two parted, got %v", now.History)
	}
	a.put(409, edit(laptop, id(6), "typed since"))
	if w := a.send("GET", nil, "Nutriterm-History", "ids", "If-None-Match", reply.Header().Get("ETag")); w.Code != 200 {
		t.Fatalf("an other diary isn't unchanged, got %d", w.Code)
	}
}

func TestTwoServersFromOneFolderStayApart(t *testing.T) {
	s, a := paired(t)
	a.put(200, edit(a.ids(), id(1), "shared"))
	folder := filepath.Join(t.TempDir(), "copy")
	if err := os.CopyFS(folder, os.DirFS(s.dir)); err != nil {
		t.Fatal(err)
	}
	b := app{t, &store{dir: folder}, a.key}
	a.put(200, edit(a.ids(), id(2), "here"))
	b.put(200, edit(b.ids(), id(3), "there"))
	here, there := a.ids(), b.ids()
	if here.Revision != there.Revision || here.DiaryID != there.DiaryID {
		t.Fatal("this test needs two diaries that look alike")
	}
	a.put(409, edit(there, id(4), "x"))
	b.put(409, edit(here, id(4), "x"))
	a.put(200, edit(here, id(4), "here"))
}

func TestLostReplyIsFoundInTheHistory(t *testing.T) {
	s, a := paired(t)
	body := a.put(200, edit(a.ids(), id(1), "sent"))
	saved := stored(t, s)
	// The reply never arrives, so the device or a proxy sends it again.
	if again := a.send("PUT", body); again.Code != 409 {
		t.Fatalf("expected 409, got %d", again.Code)
	}
	if now := a.ids(); now.Revision != 1 || !slices.Equal(now.History, []string{id(1)}) || !bytes.Equal(stored(t, s), saved) {
		t.Fatal("the upload must count once, under the id the device picked")
	}
}

func TestHistoryKeepsTheNewestThousand(t *testing.T) {
	s, a := paired(t)
	v := a.ids()
	v.Revision, v.Schema = 4000, 3
	for i := range 1000 {
		v.History = append(v.History, id(1+i))
	}
	if err := s.save(marshal(t, v)); err != nil {
		t.Fatal(err)
	}
	for i := range 3 {
		a.put(200, edit(a.ids(), id(1001+i), "more"))
	}
	now := a.ids()
	if len(now.History) != 1000 || now.History[0] != id(4) || now.History[999] != id(1003) || now.Revision != 4003 {
		t.Fatalf("expected 1000 ids ending at the newest, got %d", len(now.History))
	}
}

func TestEachKindOfReplyHasItsOwnTag(t *testing.T) {
	_, a := paired(t)
	ids := []string{"Nutriterm-History", "ids"}
	ack := func(v diary) string {
		t.Helper()
		w := a.send("PUT", marshal(t, v), "Nutriterm-Ack", "etag")
		var reply struct{ Etag string }
		if err := json.Unmarshal(w.Body.Bytes(), &reply); w.Code != 200 || err != nil {
			t.Fatalf("upload refused with %d", w.Code)
		}
		return reply.Etag
	}
	unchanged := func(tag string, headers ...string) bool {
		t.Helper()
		w := a.send("GET", nil, append(headers, "If-None-Match", tag)...)
		if !strings.Contains(w.Header().Get("Vary"), "Nutriterm-History") {
			t.Fatal("the reply depends on that header")
		}
		return w.Code == 304
	}
	v, _ := a.get()
	v.Records["note/2031-06-11"] = json.RawMessage(`{"note":"sample"}`)
	old := ack(v)
	if !unchanged(old) {
		t.Fatal("an earlier app must not download what it just sent")
	}
	// The app updates and still holds that tag, with a copy that has no ids.
	if unchanged(old, ids...) {
		t.Fatal("the updated app never learns the ids")
	}
	tag := ack(edit(a.ids(), id(1), "sample"))
	if !unchanged(tag, ids...) || unchanged(tag) {
		t.Fatal("the tag after an upload with an id belongs to the reply with ids")
	}
}

// A later version adds kinds and fields without a new schema. Apps that don't
// know them count on getting them back as they were sent.
func TestLaterKindsAndFieldsComeBackAsSent(t *testing.T) {
	const records = `{
		"entry/6a1f0d5e-3c42-4b7a-9f10-2b8e5d7c4a11": {"entry": {"date": "2031-06-11", "photo": null, "item": {"meal": "Lunch", "tags": ["<b>&", "\u2028", {"n": 9007199254740991}]}}},
		"journal/2031-06-11": {"journal": {"mood": -0.50, "foods": ["food/0c7d1a52-9b3e-4f68-8a21-5e4c7b9d0f13"], "nested": {"": [[], {}, false]}}},
		"streak": {"streak": 1.25e-7}
	}`
	parse := func(text []byte) (v any) {
		d := json.NewDecoder(bytes.NewReader(text))
		d.UseNumber()
		if err := d.Decode(&v); err != nil {
			t.Fatal(err)
		}
		return v
	}
	s, a := paired(t)
	first := edit(a.ids(), id(1), "")
	if err := json.Unmarshal([]byte(records), &first.Records); err != nil {
		t.Fatal(err)
	}
	delete(first.Records, "note/2031-06-11")
	a.put(200, first)
	file := filepath.Join(t.TempDir(), "backup.json")
	if err := s.backup(file); err != nil {
		t.Fatal(err)
	}
	saved, err := os.ReadFile(file)
	if err != nil {
		t.Fatal(err)
	}
	restored := &store{dir: t.TempDir()}
	if err := restored.restore(saved); err != nil {
		t.Fatal(err)
	}
	kept, err := restored.load()
	if err != nil {
		t.Fatal(err)
	}
	for place, got := range map[string]map[string]json.RawMessage{"download": a.ids().Records, "restored backup": kept.Records} {
		if !reflect.DeepEqual(parse(marshal(t, got)), parse([]byte(records))) {
			t.Fatalf("the %s lost or changed what a later version added", place)
		}
	}
}

func TestBackupWithOrWithoutHistoryRestores(t *testing.T) {
	s, a := paired(t)
	a.put(200, edit(a.ids(), id(1), "saved"))
	file := filepath.Join(t.TempDir(), "with.json")
	if err := s.backup(file); err != nil {
		t.Fatal(err)
	}
	with, err := os.ReadFile(file)
	if err != nil || !bytes.Contains(with, []byte(id(1))) {
		t.Fatal("expected a backup that holds the history")
	}
	for name, data := range map[string]string{"with history": string(with), "from an earlier server": earlier} {
		var want diary
		if err := json.Unmarshal([]byte(data), &want); err != nil {
			t.Fatal(err)
		}
		fresh, key := &store{dir: t.TempDir()}, strings.Repeat("c", 64)
		if err := fresh.restore([]byte(data)); err != nil {
			t.Fatalf("%s: %v", name, err)
		}
		// An earlier server can start with what this one restored.
		if bytes.Contains(stored(t, fresh), []byte("history")) {
			t.Fatalf("%s: a restored diary has no history yet", name)
		}
		if err := os.Mkdir(filepath.Join(fresh.dir, "devices"), 0700); err != nil {
			t.Fatal(err)
		}
		if err := exclusive(fresh.authFile(key), []byte("laptop")); err != nil {
			t.Fatal(err)
		}
		b := app{t, fresh, key}
		got := b.ids()
		if got.DiaryID == want.DiaryID || got.Revision != 0 || got.Schema != want.Schema ||
			len(got.History) != 0 || string(marshal(t, got.Records)) != string(marshal(t, want.Records)) {
			t.Fatalf("%s: expected a new diary with the same records", name)
		}
		b.put(200, edit(got, id(1), "after"))
	}
}

func TestFirstUploadOfADayKeepsWhatItReplaces(t *testing.T) {
	s, a := paired(t)
	folder := filepath.Join(s.dir, "automatic-backups")
	today := time.Now().Format(time.DateOnly) + ".json"
	a.put(200, edit(a.ids(), id(1), "one"))
	if _, err := os.Stat(folder); !os.IsNotExist(err) {
		t.Fatal("an empty diary was kept")
	}
	before := stored(t, s)
	a.put(200, edit(a.ids(), id(2), "two"))
	a.put(200, edit(a.ids(), id(3), "three"))
	if time.Now().Format(time.DateOnly)+".json" != today {
		t.Skip("midnight passed")
	}
	copied, err := os.ReadFile(filepath.Join(folder, today))
	if err != nil || !bytes.Equal(copied, before) {
		t.Fatalf("expected the records from before today's second upload: %v", err)
	}
	for name, mode := range map[string]os.FileMode{folder: 0700, filepath.Join(folder, today): 0600} {
		if info, _ := os.Stat(name); info.Mode().Perm() != mode {
			t.Fatalf("%s is %v", name, info.Mode())
		}
	}
	// It is an ordinary backup.
	other := store{dir: t.TempDir()}
	if err := other.restore(copied); err != nil || !bytes.Contains(stored(t, &other), []byte(`"one"`)) {
		t.Fatal("the copy can't be restored:", err)
	}
}

func TestOnlyAutomaticBackupsAreRemoved(t *testing.T) {
	s, a := paired(t)
	a.put(200, edit(a.ids(), id(1), "one"))
	folder := filepath.Join(s.dir, "automatic-backups")
	if err := os.Mkdir(folder, 0700); err != nil {
		t.Fatal(err)
	}
	for _, own := range []string{"2031-06-01 before trip.json", "2031.json", "notes.txt"} {
		if err := os.WriteFile(filepath.Join(folder, own), nil, 0600); err != nil {
			t.Fatal(err)
		}
	}
	day := time.Date(2031, 6, 1, 9, 0, 0, 0, time.Local)
	for i := range 8 {
		s.keep(day.AddDate(0, 0, i))
	}
	want := []string{"2031-06-01 before trip.json", "2031-06-04.json", "2031-06-05.json", "2031-06-06.json",
		"2031-06-07.json", "2031-06-08.json", "2031.json", "notes.txt"}
	if found := names(t, folder); !slices.Equal(found, want) {
		t.Fatalf("got %v", found)
	}
	// A clock set back still leaves the newer copies and one for that day.
	s.keep(day)
	if found := names(t, folder); len(found) != 9 || found[0] != "2031-06-01 before trip.json" || found[1] != "2031-06-01.json" {
		t.Fatalf("got %v", found)
	}
	t.Setenv("NUTRITERM_SYNC_BACKUPS", "0")
	s.keep(day.AddDate(0, 0, 9))
	if found := names(t, folder); len(found) != 9 {
		t.Fatalf("a copy was made with the switch off: %v", found)
	}
}

// A folder that takes no copy, or a file in its place, never stops a save.
func TestSavesGoOnWithoutAutomaticBackups(t *testing.T) {
	s, a := paired(t)
	a.put(200, edit(a.ids(), id(1), "one"))
	if err := os.WriteFile(filepath.Join(s.dir, "automatic-backups"), []byte("mine"), 0600); err != nil {
		t.Fatal(err)
	}
	a.put(200, edit(a.ids(), id(2), "two"))
	if b, err := os.ReadFile(filepath.Join(s.dir, "automatic-backups")); err != nil || string(b) != "mine" {
		t.Fatal("the file in the way changed")
	}
}

func compress(t *testing.T, b []byte) []byte {
	t.Helper()
	var out bytes.Buffer
	z, err := gzip.NewWriterLevel(&out, gzip.BestSpeed)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := z.Write(b); err != nil {
		t.Fatal(err)
	}
	if err := z.Close(); err != nil {
		t.Fatal(err)
	}
	return out.Bytes()
}

func TestCompressedUpload(t *testing.T) {
	s, a := paired(t)
	gz := []string{"Content-Encoding", "gzip"}
	send := func(want int, body []byte, headers ...string) {
		t.Helper()
		if w := a.send("PUT", body, headers...); w.Code != want {
			t.Fatalf("expected %d, got %d", want, w.Code)
		}
	}
	plain := marshal(t, edit(a.ids(), id(1), strings.Repeat("the same words again ", 5000)))
	packed := compress(t, plain)
	if len(packed)*20 > len(plain) {
		t.Fatal("this test needs a body that shrinks")
	}
	before := stored(t, s)
	damaged := bytes.Clone(packed)
	damaged[len(damaged)-6] ^= 1 // in the checksum
	for name, body := range map[string][]byte{
		"cut off":          packed[:len(packed)/2],
		"without its end":  packed[:len(packed)-1],
		"damaged":          damaged,
		"followed by more": append(bytes.Clone(packed), "more"...),
		"not compressed":   plain,
		"empty":            {},
	} {
		if w := a.send("PUT", body, gz...); w.Code != 400 {
			t.Fatalf("%s: expected 400, got %d", name, w.Code)
		}
	}
	for _, encoding := range []string{"br", "deflate", "gzip, gzip", "identity"} {
		send(415, packed, "Content-Encoding", encoding)
	}
	send(415, packed, append(gz, gz...)...)
	// A few kilobytes that unpack to more than a diary may take.
	bomb := func(size int) []byte {
		return compress(t, append(bytes.Clone(plain), bytes.Repeat([]byte(" "), size-len(plain))...))
	}
	send(413, bomb(limit+1), gz...)
	send(413, compress(t, bytes.Repeat([]byte{0}, 2*limit)), gz...)
	if !bytes.Equal(stored(t, s), before) {
		t.Fatal("a refused upload changed the diary")
	}
	send(200, bomb(limit), "Content-Encoding", "GZIP")
	want := edit(diary{}, "", strings.Repeat("the same words again ", 5000)).Records
	if now := a.ids(); now.Revision != 1 || string(marshal(t, now.Records)) != string(marshal(t, want)) {
		t.Fatal("expected what was sent")
	}
}

// A connection that breaks says nothing about the stream, so it may retry.
func TestCompressedUploadThatNeverEndsIsNotDamaged(t *testing.T) {
	_, a := paired(t)
	packed := compress(t, marshal(t, edit(a.ids(), id(1), "sample")))
	r := localRequest("PUT", "/v1/diary", io.MultiReader(bytes.NewReader(packed[:20]), broken{}))
	r.Header.Set("Authorization", "Bearer "+a.key)
	r.Header.Set("Content-Encoding", "gzip")
	w := httptest.NewRecorder()
	a.server.ServeHTTP(w, r)
	if w.Code != 408 {
		t.Fatalf("expected 408, got %d", w.Code)
	}
}

type broken struct{}

func (broken) Read([]byte) (int, error) { return 0, io.ErrUnexpectedEOF }
