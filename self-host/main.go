// A single diary per installation. The clients merge logical records.
// The server accepts a complete revision only when its parent is still current.
package main

import (
	"archive/zip"
	"bytes"
	"compress/gzip"
	"crypto/rand"
	"crypto/sha256"
	"embed"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log"
	"net"
	"net/http"
	"net/netip"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"sync"
	"syscall"
	"time"
	"unicode/utf8"
)

const limit = 32 << 20

// How many revisions back a device can still recognize this diary.
const remembered = 1000

var deviceName = regexp.MustCompile("^[a-zA-Z0-9][a-zA-Z0-9_-]{0,47}$")
var diaryID = regexp.MustCompile("^[a-f0-9]{8}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{12}$")
var revisionID = regexp.MustCompile("^[a-f0-9]{16}$")
var unfinished = regexp.MustCompile("^[.]pending-[0-9]+$")
var copyName = regexp.MustCompile("^[0-9]{4}-[0-9]{2}-[0-9]{2}[.]json$")

// Copies this server makes by itself, and the free space it leaves alone.
const kept = 5
const spare = 500 << 20

// Schema numbers the record format. The records stay opaque here. Clients use
// it to stop before they misread or overwrite a newer diary. Diaries from
// before 1.0 don't state one, which means 1. Return those unchanged.
//
// History has the random ids of the newest revisions, oldest first. By number
// alone, a device can't tell that an older copy of this folder was put back
// and went on differently. Diaries from before 1.0 start without any.
type snapshot struct {
	DiaryID  string                     `json:"diary_id"`
	Revision uint64                     `json:"revision"`
	Schema   uint32                     `json:"schema,omitempty"`
	History  []string                   `json:"history,omitempty"`
	Records  map[string]json.RawMessage `json:"records"`
}

// A device names the revision it edited and picks the id of the one it makes.
// If the reply gets lost, that id tells whether the upload arrived.
type upload struct {
	snapshot
	parent, next string
}

type store struct {
	dir string
	mu  sync.Mutex
}

func (s *store) authFile(token string) string {
	hash := sha256.Sum256([]byte(token))
	return filepath.Join(s.dir, "devices", hex.EncodeToString(hash[:]))
}

func (s *store) authorized(r *http.Request) bool {
	auth := r.Header.Get("Authorization")
	token, ok := strings.CutPrefix(auth, "Bearer ")
	if !ok || len(token) != 64 {
		return false
	}
	b, err := os.ReadFile(s.authFile(token))
	return err == nil && deviceName.Match(b)
}

var errFull = errors.New("No space left")

// Name the one cause an owner can fix, without the path of a file that is
// already gone. Any other error stays as it is.
func explain(err error) error {
	if errors.Is(err, syscall.ENOSPC) || errors.Is(err, syscall.EDQUOT) {
		return errFull
	}
	return err
}

func unlessFull(err error, text string) error {
	if errors.Is(err, errFull) {
		return err
	}
	return errors.New(text)
}

// Write all of a new file and wait until it is on the disk.
func finish(f *os.File, b []byte) error {
	_, err := f.Write(b)
	if err == nil {
		err = f.Sync()
	}
	if closeErr := f.Close(); err == nil {
		err = closeErr
	}
	return err
}

// A new name survives a power cut only once its folder is on the disk, too.
func flush(folder string) error {
	f, err := os.Open(folder)
	if err != nil {
		return err
	}
	defer f.Close()
	err = f.Sync()
	// Some network and USB file systems can't do this.
	if errors.Is(err, syscall.EINVAL) || errors.Is(err, syscall.ENOTSUP) {
		return nil
	}
	return err
}

// Never replace a file. Part of one takes space and can pass for a whole
// one, so a file that can't be finished is removed.
func exclusive(path string, b []byte) error {
	f, err := os.OpenFile(path, os.O_WRONLY|os.O_CREATE|os.O_EXCL, 0600)
	if err != nil {
		return explain(err)
	}
	if err = finish(f, b); err == nil {
		err = flush(filepath.Dir(path))
	}
	if err != nil {
		os.Remove(path)
	}
	return explain(err)
}

// Pairing runs on the server console. Never log a token or put it on a URL.
func prepare(path string) error {
	var key [32]byte
	if _, err := rand.Read(key[:]); err != nil {
		return err
	}
	token := hex.EncodeToString(key[:])
	if err := exclusive(path, []byte(token+"\n")); err != nil {
		return unlessFull(err, "could not create a new private token file")
	}
	return nil
}

func (s *store) pair(name, path string) error {
	if !deviceName.MatchString(name) {
		return errors.New("invalid device name")
	}
	if err := prepare(path); err != nil {
		return err
	}
	err := s.register(name, path)
	if err != nil {
		// This key opens nothing, and its file would block the next try.
		os.Remove(path)
	}
	return err
}

// Only register a Docker device after the private file has been delivered.
func (s *store) register(name, path string) error {
	if !deviceName.MatchString(name) {
		return errors.New("use 1–48 letters, digits, - or _ for the device name")
	}
	raw, err := os.ReadFile(path)
	if err != nil || len(raw) != 65 {
		return errors.New("invalid device file")
	}
	token := strings.TrimSpace(string(raw))
	if _, err := hex.DecodeString(token); err != nil || len(token) != 64 {
		return errors.New("invalid device file")
	}
	lock, err := os.OpenFile(filepath.Join(s.dir, "devices.lock"), os.O_RDWR|os.O_CREATE, 0600)
	if err != nil {
		return err
	}
	defer lock.Close()
	if err := syscall.Flock(int(lock.Fd()), syscall.LOCK_EX); err != nil {
		return err
	}
	devices := filepath.Join(s.dir, "devices")
	entries, err := os.ReadDir(devices)
	if err != nil {
		return err
	}
	for _, entry := range entries {
		if len(entry.Name()) == 64 {
			existing, err := os.ReadFile(filepath.Join(devices, entry.Name()))
			if err != nil {
				return errors.New("could not check device registry")
			}
			if string(existing) == name {
				return errors.New("device already paired. Choose another name or revoke the old device first")
			}
		}
	}
	if err := exclusive(s.authFile(token), []byte(name)); err != nil {
		return unlessFull(err, "could not register this device")
	}
	return nil
}

func (s *store) devices(revoke string) error {
	entries, err := os.ReadDir(filepath.Join(s.dir, "devices"))
	if err != nil {
		return err
	}
	found := false
	for _, entry := range entries {
		if len(entry.Name()) != 64 || !entry.Type().IsRegular() {
			continue
		}
		path := filepath.Join(s.dir, "devices", entry.Name())
		name, err := os.ReadFile(path)
		if err != nil {
			return errors.New("could not read device registry")
		}
		if !deviceName.Match(name) {
			continue
		}
		if revoke == "" {
			fmt.Println(string(name))
		} else if string(name) == revoke {
			if err := os.Rename(path, path+".revoked"); err != nil {
				return errors.New("revocation failed")
			}
			found = true
		}
	}
	if revoke != "" && !found {
		return errors.New("no matching device")
	}
	return nil
}

// A diary as this server stores it, or a backup of one.
func decode(b []byte) (snapshot, error) {
	v, err := decodeAny(b)
	if err == nil && (v.parent != "" || v.next != "") {
		err = errors.New("invalid snapshot")
	}
	if err != nil {
		return snapshot{}, err
	}
	return v.snapshot, nil
}

// The server alone keeps the history, so an upload can't claim one.
func decodeUpload(b []byte) (upload, error) {
	v, err := decodeAny(b)
	if err == nil && v.History != nil {
		err = errors.New("invalid upload")
	}
	return v, err
}

func decodeAny(b []byte) (upload, error) {
	var v upload
	if !utf8.Valid(b) || len(b) > limit {
		return v, errors.New("invalid snapshot")
	}
	// Check the envelope first so an absent revision cannot mean revision zero.
	var header struct {
		DiaryID  string                     `json:"diary_id"`
		Revision *uint64                    `json:"revision"`
		Schema   *uint32                    `json:"schema"`
		History  []string                   `json:"history"`
		Parent   *string                    `json:"parent"`
		Next     *string                    `json:"next"`
		Records  map[string]json.RawMessage `json:"records"`
	}
	d := json.NewDecoder(bytes.NewReader(b))
	d.DisallowUnknownFields()
	if d.Decode(&header) != nil || d.Decode(new(any)) != io.EOF || header.Revision == nil || header.Records == nil {
		return v, errors.New("invalid snapshot")
	}
	if len(header.History) > remembered {
		return v, errors.New("invalid history")
	}
	ids := header.History
	if header.Parent != nil {
		v.parent = *header.Parent
		ids = append(ids, v.parent)
	}
	if header.Next != nil {
		v.next = *header.Next
		ids = append(ids, v.next)
	}
	for _, id := range ids {
		if !revisionID.MatchString(id) {
			return v, errors.New("invalid revision id")
		}
	}
	for k, r := range header.Records {
		if len(k) == 0 || len(k) > 400 || len(r) == 0 || r[0] != '{' {
			return v, errors.New("expected named record objects")
		}
	}
	if !diaryID.MatchString(header.DiaryID) {
		return v, errors.New("invalid diary id")
	}
	if *header.Revision == ^uint64(0) {
		return v, errors.New("invalid revision")
	}
	v.snapshot = snapshot{DiaryID: header.DiaryID, Revision: *header.Revision, History: header.History, Records: header.Records}
	if header.Schema != nil {
		if *header.Schema == 0 {
			return v, errors.New("invalid schema")
		}
		v.Schema = *header.Schema
	}
	return v, nil
}

// Only one process at a time may change the diary in this folder. A crash can
// leave an unfinished save as large as the diary, which only the process with
// this lock can tell from one that is still being written.
func (s *store) claim() (*os.File, error) {
	lock, err := os.OpenFile(filepath.Join(s.dir, "serve.lock"), os.O_RDWR|os.O_CREATE, 0600)
	if err != nil {
		return nil, err
	}
	if syscall.Flock(int(lock.Fd()), syscall.LOCK_EX|syscall.LOCK_NB) != nil {
		lock.Close()
		return nil, errors.New("this diary is already in use")
	}
	entries, _ := os.ReadDir(s.dir)
	for _, entry := range entries {
		if entry.Type().IsRegular() && unfinished.MatchString(entry.Name()) {
			os.Remove(filepath.Join(s.dir, entry.Name()))
		}
	}
	return lock, nil
}

// Never replace a diary. The caller holds the lock, so none appears meanwhile.
func (s *store) create(schema uint32, records map[string]json.RawMessage) error {
	path := filepath.Join(s.dir, "diary.json")
	if _, err := os.Lstat(path); !os.IsNotExist(err) {
		if err == nil {
			err = &os.PathError{Op: "create", Path: path, Err: os.ErrExist}
		}
		return err
	}
	var id [16]byte
	if _, err := rand.Read(id[:]); err != nil {
		return err
	}
	id[6] = id[6]&0x0f | 0x40
	id[8] = id[8]&0x3f | 0x80
	name := fmt.Sprintf("%x-%x-%x-%x-%x", id[:4], id[4:6], id[6:8], id[8:10], id[10:])
	b, err := json.Marshal(snapshot{DiaryID: name, Schema: schema, Records: records})
	if err != nil {
		return err
	}
	if len(b)+1 > limit {
		return errors.New("diary exceeds the size limit")
	}
	return s.save(b)
}

func (s *store) initialize() error {
	err := s.create(0, map[string]json.RawMessage{})
	if errors.Is(err, os.ErrExist) {
		return nil
	}
	return err
}

// A restore forks history. A device that saw a newer revision must never
// mistake a missing row on the restored server for an intentional deletion.
func (s *store) restore(b []byte) error {
	v, err := decode(b)
	if err != nil {
		return err
	}
	return s.create(v.Schema, v.Records)
}

func (s *store) load() (snapshot, error) {
	b, err := os.ReadFile(filepath.Join(s.dir, "diary.json"))
	if err != nil {
		return snapshot{}, err
	}
	v, err := decode(b)
	if err != nil {
		return v, fmt.Errorf("diary.json: %w", err)
	}
	return v, nil
}

// Only records that reached this server. An unpaired web diary leaves Sync
// empty, and saving that would look like a backup of a diary it lacks.
func (s *store) backup(path string) error {
	v, err := s.load()
	if os.IsNotExist(err) || err == nil && len(v.Records) == 0 {
		return errors.New("nothing has synced to this server yet, so there is nothing to save. Your diary is in the web host or on your devices. Make a full backup instead")
	}
	if err != nil {
		return err
	}
	data, err := json.Marshal(v)
	if err != nil {
		return err
	}
	if err := exclusive(path, data); err != nil {
		return unlessFull(err, "could not create the backup. Choose a new filename in a folder you can write to")
	}
	return nil
}

// The first upload of a day keeps the records as they were before it. A save
// replaces the file and never writes to it, so another name for it is a whole
// copy that costs nothing until then. Trouble here never holds up a save.
func (s *store) keep(now time.Time) {
	if os.Getenv("NUTRITERM_SYNC_BACKUPS") == "0" {
		return
	}
	live, folder := filepath.Join(s.dir, "diary.json"), filepath.Join(s.dir, "automatic-backups")
	name := filepath.Join(folder, now.Format(time.DateOnly)+".json")
	if _, err := os.Lstat(name); !os.IsNotExist(err) {
		return
	}
	var disk syscall.Statfs_t
	info, err := os.Stat(live)
	if err == nil {
		err = syscall.Statfs(s.dir, &disk)
	}
	if err != nil || uint64(disk.Bavail)*uint64(disk.Bsize) < uint64(info.Size())+spare {
		return
	}
	if err = os.Mkdir(folder, 0700); err == nil || os.IsExist(err) {
		err = os.Link(live, name)
	}
	if err != nil {
		log.Print("Could not keep an automatic backup: ", err)
		return
	}
	entries, _ := os.ReadDir(folder)
	entries = slices.DeleteFunc(entries, func(entry os.DirEntry) bool {
		return !entry.Type().IsRegular() || !copyName.MatchString(entry.Name())
	})
	// Oldest first. A clock that was wrong can't push out today's own copy.
	for len(entries) > kept {
		if entries[0].Name() != filepath.Base(name) {
			os.Remove(filepath.Join(folder, entries[0].Name()))
		}
		entries = entries[1:]
	}
}

// Atomic rename within the data volume. After a crash the previous or
// next revision is readable, with no partial write visible to clients.
func (s *store) save(data []byte) error {
	f, err := os.CreateTemp(s.dir, ".pending-")
	if err != nil {
		return explain(err)
	}
	defer os.Remove(f.Name())
	if err = finish(f, data); err == nil {
		err = os.Rename(f.Name(), filepath.Join(s.dir, "diary.json"))
	}
	if err == nil {
		err = flush(s.dir)
	}
	return explain(err)
}

func acceptsGzip(header string) bool {
	for _, encoding := range strings.Split(header, ",") {
		name, options, hasOptions := strings.Cut(encoding, ";")
		if strings.EqualFold(strings.TrimSpace(name), "gzip") {
			if !hasOptions {
				return true
			}
			q, value, ok := strings.Cut(strings.TrimSpace(options), "=")
			quality, err := strconv.ParseFloat(strings.TrimSpace(value), 64)
			return ok && strings.EqualFold(strings.TrimSpace(q), "q") && err == nil && quality > 0 && quality <= 1
		}
	}
	return false
}

// A restored file can reuse a revision. Bind the validator to its
// contents, using the same weak tag for both negotiated encodings. Replies
// with and without ids differ, so an app that starts to ask for them can't be
// told that its copy without any is current.
func entityTag(data []byte, ids bool) string {
	hash := sha256.New()
	hash.Write(data)
	if ids {
		hash.Write([]byte("history"))
	}
	return fmt.Sprintf(`W/"%x"`, hash.Sum(nil))
}

// Clients from before revision ids refuse a field they don't know. The others
// need it even while it is empty, because servers from before don't have it.
func represent(v snapshot, ids bool) ([]byte, error) {
	if !ids {
		v.History = nil
		return json.Marshal(v)
	}
	return json.Marshal(struct {
		snapshot
		History []string `json:"history"`
	}{v, append([]string{}, v.History...)})
}

func (s *store) download(w http.ResponseWriter, r *http.Request) {
	data, err := os.ReadFile(filepath.Join(s.dir, "diary.json"))
	if err != nil {
		log.Print(err)
		w.WriteHeader(http.StatusInternalServerError)
		return
	}
	ids := r.Header.Get("Nutriterm-History") == "ids"
	tag := entityTag(data, ids)
	w.Header().Set("ETag", tag)
	w.Header().Set("Vary", "Accept-Encoding, Nutriterm-History")
	if r.Header.Get("If-None-Match") == tag {
		w.WriteHeader(http.StatusNotModified)
		return
	}
	v, err := decode(data)
	if err == nil && ids != (len(v.History) > 0) {
		data, err = represent(v, ids)
	}
	if err != nil {
		log.Print("diary.json: ", err)
		w.WriteHeader(http.StatusInternalServerError)
		return
	}
	w.Header().Set("Content-Type", "application/json")
	if acceptsGzip(r.Header.Get("Accept-Encoding")) {
		w.Header().Set("Content-Encoding", "gzip")
		writer, err := gzip.NewWriterLevel(w, gzip.BestSpeed)
		if err != nil {
			w.WriteHeader(http.StatusInternalServerError)
			return
		}
		_, _ = writer.Write(data)
		_ = writer.Close()
		return
	}
	_, _ = w.Write(data)
}

// A few kilobytes can unpack to gigabytes, so the limit counts what comes out.
func unpack(b []byte) ([]byte, int) {
	reader, err := gzip.NewReader(bytes.NewReader(b))
	if err != nil {
		return nil, http.StatusBadRequest
	}
	data, err := io.ReadAll(io.LimitReader(reader, limit+1))
	if len(data) > limit {
		return nil, http.StatusRequestEntityTooLarge
	}
	if err != nil {
		return nil, http.StatusBadRequest
	}
	return data, http.StatusOK
}

// Only build inputs, never the working directory or a paired diary.
//
//go:embed main.go go.mod Dockerfile compose.yaml .dockerignore transfer.sh README.md LICENSE LICENSE-APACHE NOTICE
var sourceFiles embed.FS

func writeSource(w io.Writer) error {
	archive := zip.NewWriter(w)
	if err := archive.AddFS(sourceFiles); err != nil {
		return err
	}
	return archive.Close()
}

func (s *store) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	w.Header().Set("Link", `</source.zip>; rel="describedby"; title="Nutriterm Sync source (AGPL-3.0-only)"`)
	w.Header().Set("Cache-Control", "no-store")
	w.Header().Set("X-Content-Type-Options", "nosniff")
	if r.URL.Path == "/healthz" && r.Method == "GET" {
		w.WriteHeader(204)
		return
	}
	source := r.URL.Path == "/source.zip" && r.Method == "GET"
	if (!source && r.URL.Path != "/v1/diary") || r.URL.RawQuery != "" {
		w.WriteHeader(404)
		return
	}
	if !s.authorized(r) {
		w.WriteHeader(401)
		return
	}
	if source {
		w.Header().Set("Content-Type", "application/zip")
		w.Header().Set("Content-Disposition", `attachment; filename="nutriterm-sync-source.zip"`)
		if err := writeSource(w); err != nil {
			log.Print("Unable to complete source download")
		}
		return
	}
	var incoming upload
	switch r.Method {
	case "GET":
	case "PUT":
		encoding := strings.Join(r.Header.Values("Content-Encoding"), ",")
		compressed := strings.EqualFold(encoding, "gzip")
		if encoding != "" && !compressed {
			w.WriteHeader(http.StatusUnsupportedMediaType)
			return
		}
		if r.ContentLength > limit {
			w.WriteHeader(413)
			return
		}
		// Large, authenticated snapshots can take longer than the default
		// 45s on an uplink. Keep the shorter budget for small requests.
		if r.ContentLength > 3<<20 {
			budget := min(195, 30+r.ContentLength/(128<<10))
			end := time.Now().Add(time.Duration(budget) * time.Second)
			controller := http.NewResponseController(w)
			_ = controller.SetReadDeadline(end)
			_ = controller.SetWriteDeadline(end.Add(15 * time.Second))
		}
		body, err := io.ReadAll(http.MaxBytesReader(w, r.Body, limit))
		if err != nil {
			// A stalled or incomplete upload says nothing about its size.
			var tooLarge *http.MaxBytesError
			if errors.As(err, &tooLarge) {
				w.WriteHeader(http.StatusRequestEntityTooLarge)
			} else {
				w.WriteHeader(http.StatusRequestTimeout)
			}
			return
		}
		if compressed {
			var status int
			if body, status = unpack(body); status != http.StatusOK {
				w.WriteHeader(status)
				return
			}
		}
		incoming, err = decodeUpload(body)
		if err != nil {
			w.WriteHeader(400)
			return
		}
	default:
		w.Header().Set("Allow", "GET, PUT")
		w.WriteHeader(405)
		return
	}
	// Never hold the diary lock while waiting for a device to receive a
	// snapshot or acknowledgement. The snapshot is immutable after loading.
	if r.Method == "GET" {
		s.download(w, r)
		return
	}
	status, tag := s.commit(r, &incoming)
	if status != http.StatusOK {
		w.WriteHeader(status)
		return
	}
	// commit increments revision, so this PUT transformed the representation
	// and cannot return an HTTP validator (RFC 9110 §9.3.4). Older clients
	// reject unknown JSON fields. Only opt-in clients get the next GET's tag.
	ack := map[string]any{"revision": incoming.Revision, "diary_id": incoming.DiaryID}
	if r.Header.Get("Nutriterm-Ack") == "etag" {
		ack["etag"] = tag
	}
	w.Header().Set("Content-Type", "application/json")
	_ = json.NewEncoder(w).Encode(ack)
}

// Reads see an entire old or new file through save's atomic rename. Only
// writers must serialize the revision comparison and replacement.
func (s *store) commit(r *http.Request, incoming *upload) (int, string) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if !s.authorized(r) {
		return http.StatusUnauthorized, ""
	}
	v, err := s.load()
	if err != nil {
		log.Print(err)
		return http.StatusInternalServerError, ""
	}
	// The format never goes backwards. A client that lowers it didn't read
	// the diary it is replacing.
	if incoming.DiaryID != v.DiaryID || incoming.Revision != v.Revision || incoming.Schema < v.Schema {
		return http.StatusConflict, ""
	}
	// Clients from before revision ids name neither. Their number has to do.
	ids := incoming.parent != "" || incoming.next != ""
	newest := ""
	if n := len(v.History); n > 0 {
		newest = v.History[n-1]
	}
	if ids && incoming.parent != newest {
		return http.StatusConflict, ""
	}
	if incoming.Revision == ^uint64(0)-1 {
		return http.StatusConflict, ""
	}
	if incoming.next == "" {
		var random [8]byte
		if _, err := rand.Read(random[:]); err != nil {
			return http.StatusInternalServerError, ""
		}
		incoming.next = hex.EncodeToString(random[:])
	}
	if slices.Contains(v.History, incoming.next) {
		return http.StatusBadRequest, ""
	}
	incoming.Revision++
	incoming.History = append(v.History, incoming.next)
	if extra := len(incoming.History) - remembered; extra > 0 {
		incoming.History = incoming.History[extra:]
	}
	b, err := json.Marshal(incoming.snapshot)
	if err != nil || len(b)+1 > limit {
		return http.StatusRequestEntityTooLarge, ""
	}
	if len(v.Records) > 0 {
		s.keep(time.Now())
	}
	if err = s.save(b); err != nil {
		log.Print("Could not save the diary: ", err)
		return http.StatusInternalServerError, ""
	}
	return http.StatusOK, entityTag(b, ids)
}

// Tailscale gives its devices these addresses.
var tailnet = netip.MustParsePrefix("100.64.0.0/10")

// The server speaks plain HTTP, so it only answers this computer and its own
// network. An HTTPS proxy in front connects from there, too. The apps go by
// the same rules in src/home_network.rs.
func nearby(address string) bool {
	peer, err := netip.ParseAddrPort(address)
	ip := peer.Addr().Unmap()
	return err == nil && (ip.IsLoopback() || ip.IsPrivate() || ip.IsLinkLocalUnicast() || tailnet.Contains(ip))
}

// The address that other devices at home can use. Asking the system for a
// route sends nothing.
func homeAddress() (string, error) {
	found := func(ip net.IP) bool {
		return ip.To4() != nil && !ip.IsLoopback() && nearby(net.JoinHostPort(ip.String(), "1"))
	}
	if route, err := net.Dial("udp4", "192.0.2.1:9"); err == nil {
		ip := route.LocalAddr().(*net.UDPAddr).IP
		route.Close()
		if found(ip) {
			return ip.String(), nil
		}
	}
	all, err := net.InterfaceAddrs()
	if err != nil {
		return "", err
	}
	for _, address := range all {
		if network, ok := address.(*net.IPNet); ok && found(network.IP) {
			return network.IP.String(), nil
		}
	}
	return "", errors.New("this computer has no home network address")
}

// Each request can hold a whole diary in memory, so only four run at once.
func newServer(addr string, s *store) *http.Server {
	active := make(chan struct{}, 4)
	var warned sync.Once
	handler := http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if !nearby(r.RemoteAddr) {
			warned.Do(func() {
				log.Print("Refused a request from the internet. Sync needs an HTTPS proxy there.")
			})
			w.WriteHeader(http.StatusForbidden)
			return
		}
		select {
		case active <- struct{}{}:
			defer func() { <-active }()
		default:
			w.Header().Set("Retry-After", "2")
			w.WriteHeader(503)
			return
		}
		s.ServeHTTP(w, r)
	})
	return &http.Server{Addr: addr, Handler: handler, ReadHeaderTimeout: 5 * time.Second, ReadTimeout: 45 * time.Second, WriteTimeout: 60 * time.Second, IdleTimeout: 30 * time.Second, MaxHeaderBytes: 8192, ErrorLog: log.New(io.Discard, "", 0)}
}

func run(args []string) error {
	dir := os.Getenv("NUTRITERM_SYNC_DATA")
	if dir == "" {
		dir = "data"
	}
	if err := os.MkdirAll(filepath.Join(dir, "devices"), 0700); err != nil {
		return err
	}
	s := store{dir: dir}
	switch {
	case len(args) == 2 && args[0] == "prepare" && strings.HasPrefix(args[1], "nutriterm-") && filepath.Base(args[1]) == args[1]:
		return prepare(filepath.Join(dir, args[1]))
	case len(args) == 3 && args[0] == "register" && strings.HasPrefix(args[2], "nutriterm-") && filepath.Base(args[2]) == args[2]:
		return s.register(args[1], filepath.Join(dir, args[2]))
	case len(args) == 2 && args[0] == "collected" && strings.HasPrefix(args[1], "nutriterm-") && filepath.Base(args[1]) == args[1]:
		// Remove only a temporary file delivered by transfer.sh.
		return os.Remove(filepath.Join(dir, args[1]))
	case len(args) == 3 && args[0] == "pair":
		return s.pair(args[1], args[2])
	case len(args) == 1 && args[0] == "address":
		address, err := homeAddress()
		if err == nil {
			fmt.Println(address)
		}
		return err
	case len(args) == 1 && args[0] == "devices":
		return s.devices("")
	case len(args) == 2 && args[0] == "revoke" && deviceName.MatchString(args[1]):
		return s.devices(args[1])
	case len(args) == 2 && args[0] == "backup":
		return s.backup(args[1])
	case len(args) == 2 && args[0] == "restore":
		source := os.Stdin
		if args[1] != "-" {
			file, err := os.Open(args[1])
			if err != nil {
				return err
			}
			defer file.Close()
			source = file
		}
		b, err := io.ReadAll(io.LimitReader(source, limit+1))
		if err != nil {
			return err
		}
		lock, err := s.claim()
		if err != nil {
			return err
		}
		defer lock.Close()
		return s.restore(b)
	case len(args) == 1 && args[0] == "serve":
		lock, err := s.claim()
		if err != nil {
			return err
		}
		defer lock.Close()
		if err = s.initialize(); err != nil {
			return err
		}
		if _, err = s.load(); err != nil {
			return err
		}
		addr := os.Getenv("NUTRITERM_SYNC_LISTEN")
		if addr == "" {
			addr = "127.0.0.1:8174"
		}
		return newServer(addr, &s).ListenAndServe()
	default:
		return errors.New("usage: nutriterm-sync serve | address | pair NAME OUTPUT_FILE | devices | revoke NAME | backup NEW_FILE | restore BACKUP_FILE")
	}
}

func main() {
	if err := run(os.Args[1:]); err != nil {
		log.Fatal(err)
	}
}
