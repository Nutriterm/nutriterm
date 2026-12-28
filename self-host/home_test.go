package main

import (
	"encoding/json"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"os"
	"testing"
)

// The server refuses the made-up internet address that httptest gives a request.
func localRequest(method, path string, body io.Reader) *http.Request {
	r := httptest.NewRequest(method, path, body)
	r.RemoteAddr = "127.0.0.1:50000"
	return r
}

// The apps follow the same list.
func TestOnlyNearbyDevicesReachTheServer(t *testing.T) {
	b, err := os.ReadFile("../tests/fixtures/home-network.json")
	if err != nil {
		t.Fatal(err)
	}
	var list struct{ Nearby, Far []string }
	if err := json.Unmarshal(b, &list); err != nil {
		t.Fatal(err)
	}
	if len(list.Nearby) == 0 || len(list.Far) == 0 {
		t.Fatal("empty list")
	}
	handler := newServer("", &store{dir: t.TempDir()}).Handler
	status := func(address string) int {
		r := httptest.NewRequest("GET", "/healthz", nil)
		r.RemoteAddr = address
		w := httptest.NewRecorder()
		handler.ServeHTTP(w, r)
		return w.Code
	}
	for _, ip := range list.Nearby {
		if code := status(net.JoinHostPort(ip, "50000")); code != 204 {
			t.Errorf("%s got %d", ip, code)
		}
	}
	for _, ip := range list.Far {
		if code := status(net.JoinHostPort(ip, "50000")); code != 403 {
			t.Errorf("%s got %d", ip, code)
		}
	}
	if status("") != 403 || status("@") != 403 {
		t.Error("answered a peer without an address")
	}
}

func TestHomeAddressIsOnThisNetwork(t *testing.T) {
	ip, err := homeAddress()
	if err != nil {
		t.Skip(err)
	}
	if parsed := net.ParseIP(ip); parsed.To4() == nil || parsed.IsLoopback() || !nearby(net.JoinHostPort(ip, "1")) {
		t.Fatalf("%s is no home address", ip)
	}
}
