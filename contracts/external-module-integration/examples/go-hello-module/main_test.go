package main

import (
	"bytes"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"strconv"
	"strings"
	"testing"
	"time"
)

func testServer(t *testing.T) *Server {
	t.Helper()
	raw, err := os.ReadFile("manifest.json")
	if err != nil {
		t.Fatal(err)
	}
	return &Server{
		manifestPath: "manifest.json",
		manifest:     raw,
		keys:         map[string][]byte{"dev": []byte("dev-secret")},
		seenEvents:   map[string]time.Time{},
		seenNonces:   map[string]time.Time{},
	}
}

func signedRequest(t *testing.T, srv *Server, body []byte, eventID, eventType string, at time.Time) *http.Request {
	t.Helper()
	ts := strconv.FormatInt(at.Unix(), 10)
	nonce := "nonce-" + eventID + "-" + strconv.FormatInt(time.Now().UnixNano(), 10)
	req := httptest.NewRequest(http.MethodPost, "/internal/events", bytes.NewReader(body))
	req.Header.Set("X-Base-Event-Id", eventID)
	req.Header.Set("X-Base-Event-Type", eventType)
	req.Header.Set("X-Base-Timestamp", ts)
	req.Header.Set("X-Base-Nonce", nonce)
	req.Header.Set("X-Base-Key-Id", "dev")
	req.Header.Set("X-Base-Signature", "v1="+SignEvent(srv.keys["dev"], eventID, eventType, ts, nonce, body))
	return req
}

func TestHealthAndReady(t *testing.T) {
	srv := testServer(t)
	handler := srv.Routes()

	for _, path := range []string{"/healthz", "/readyz"} {
		w := httptest.NewRecorder()
		handler.ServeHTTP(w, httptest.NewRequest(http.MethodGet, path, nil))
		if w.Code != http.StatusOK {
			t.Fatalf("%s = %d", path, w.Code)
		}
	}
}

func TestManifest(t *testing.T) {
	srv := testServer(t)
	w := httptest.NewRecorder()
	srv.Routes().ServeHTTP(w, httptest.NewRequest(http.MethodGet, "/internal/manifest", nil))
	if w.Code != http.StatusOK {
		t.Fatalf("manifest = %d", w.Code)
	}
	var payload map[string]any
	if err := json.Unmarshal(w.Body.Bytes(), &payload); err != nil {
		t.Fatalf("manifest is not JSON: %v", err)
	}
	if payload["id"] != "hello" {
		t.Fatalf("unexpected id: %v", payload["id"])
	}
}

func TestValidEventAppliedOnce(t *testing.T) {
	srv := testServer(t)
	handler := srv.Routes()
	body := []byte(`{"id":"e1","type":"config.changed"}`)

	w := httptest.NewRecorder()
	handler.ServeHTTP(w, signedRequest(t, srv, body, "e1", "config.changed", time.Now()))
	if w.Code != http.StatusAccepted {
		t.Fatalf("first = %d", w.Code)
	}

	// 同一 event id 重放：仍然 202，但只应用一次。
	w = httptest.NewRecorder()
	handler.ServeHTTP(w, signedRequest(t, srv, body, "e1", "config.changed", time.Now()))
	if w.Code != http.StatusAccepted {
		t.Fatalf("duplicate = %d", w.Code)
	}
	if srv.handled != 1 {
		t.Fatalf("handled = %d, want 1", srv.handled)
	}
}

func TestTamperedBodyRejected(t *testing.T) {
	srv := testServer(t)
	req := signedRequest(t, srv, []byte(`{"id":"e2"}`), "e2", "config.changed", time.Now())
	req.Body = http.NoBody
	req = httptest.NewRequest(http.MethodPost, "/internal/events", strings.NewReader(`{"id":"e2","x":1}`))
	req.Header = signedRequest(t, srv, []byte(`{"id":"e2"}`), "e2", "config.changed", time.Now()).Header

	w := httptest.NewRecorder()
	srv.Routes().ServeHTTP(w, req)
	if w.Code != http.StatusUnauthorized {
		t.Fatalf("tampered = %d, want 401", w.Code)
	}
}

func TestExpiredTimestampRejected(t *testing.T) {
	srv := testServer(t)
	req := signedRequest(t, srv, []byte(`{}`), "e3", "config.changed", time.Now().Add(-10*time.Minute))
	w := httptest.NewRecorder()
	srv.Routes().ServeHTTP(w, req)
	if w.Code != http.StatusUnauthorized {
		t.Fatalf("expired = %d, want 401", w.Code)
	}
}

func TestUnknownKeyRejected(t *testing.T) {
	srv := testServer(t)
	req := signedRequest(t, srv, []byte(`{}`), "e4", "config.changed", time.Now())
	req.Header.Set("X-Base-Key-Id", "nope")
	w := httptest.NewRecorder()
	srv.Routes().ServeHTTP(w, req)
	if w.Code != http.StatusUnauthorized {
		t.Fatalf("unknown key = %d, want 401", w.Code)
	}
}

func TestMissingHeadersRejected(t *testing.T) {
	srv := testServer(t)
	w := httptest.NewRecorder()
	srv.Routes().ServeHTTP(w, httptest.NewRequest(http.MethodPost, "/internal/events", strings.NewReader(`{}`)))
	if w.Code != http.StatusUnauthorized {
		t.Fatalf("missing headers = %d, want 401", w.Code)
	}
}

func TestUnknownEventTypeAccepted(t *testing.T) {
	srv := testServer(t)
	w := httptest.NewRecorder()
	srv.Routes().ServeHTTP(w, signedRequest(t, srv, []byte(`{}`), "e5", "future.event", time.Now()))
	if w.Code != http.StatusAccepted {
		t.Fatalf("unknown type = %d, want 202", w.Code)
	}
}
