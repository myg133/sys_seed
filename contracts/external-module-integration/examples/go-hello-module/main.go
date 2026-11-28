// Hello Module: 外部模块接入契约的最小 Go 实现。
//
// 它只做契约要求的最小面：
//   - GET /healthz            存活
//   - GET /readyz             就绪（manifest 已加载）
//   - GET /internal/manifest  Pull 模式返回 manifest
//   - POST /internal/events   接收平台事件（HMAC 验签、去重）
//
// 配置查询（平台侧）用 FetchEffectiveConfig 演示；是否接入由应用决定。
package main

import (
	"crypto/hmac"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"io"
	"log"
	"net/http"
	"os"
	"strconv"
	"strings"
	"sync"
	"time"
)

const (
	maxClockSkew = 300 * time.Second
	nonceWindow  = 10 * time.Minute
	eventWindow  = 24 * time.Hour
)

type Server struct {
	manifestPath string
	manifest     []byte
	keys         map[string][]byte

	mu          sync.Mutex
	seenEvents  map[string]time.Time
	seenNonces  map[string]time.Time
	handled     int
}

func main() {
	addr := env("HELLO_ADDR", ":8099")
	path := env("HELLO_MANIFEST", "manifest.json")
	raw, err := os.ReadFile(path)
	if err != nil {
		log.Fatalf("read manifest: %v", err)
	}
	srv := &Server{
		manifestPath: path,
		manifest:     raw,
		keys:         parseKeys(env("HELLO_KEYS", "dev:dev-secret")),
		seenEvents:   map[string]time.Time{},
		seenNonces:   map[string]time.Time{},
	}
	log.Printf("hello-module listening on %s", addr)
	if err := http.ListenAndServe(addr, srv.Routes()); err != nil {
		log.Fatal(err)
	}
}

func env(key, fallback string) string {
	if value := os.Getenv(key); value != "" {
		return value
	}
	return fallback
}

func parseKeys(raw string) map[string][]byte {
	keys := map[string][]byte{}
	for _, pair := range strings.Split(raw, ",") {
		parts := strings.SplitN(strings.TrimSpace(pair), ":", 2)
		if len(parts) == 2 && parts[0] != "" {
			keys[parts[0]] = []byte(parts[1])
		}
	}
	return keys
}

func (s *Server) Routes() http.Handler {
	mux := http.NewServeMux()
	mux.HandleFunc("/healthz", func(w http.ResponseWriter, _ *http.Request) {
		w.WriteHeader(http.StatusOK)
		_, _ = io.WriteString(w, "ok")
	})
	mux.HandleFunc("/readyz", func(w http.ResponseWriter, _ *http.Request) {
		w.Header().Set("Content-Type", "application/json")
		if len(s.manifest) == 0 {
			w.WriteHeader(http.StatusServiceUnavailable)
			_, _ = io.WriteString(w, `{"status":"not-ready","checks":{"manifest":"missing"}}`)
			return
		}
		_, _ = io.WriteString(w, `{"status":"ready","checks":{"manifest":"ok"}}`)
	})
	mux.HandleFunc("/internal/manifest", s.handleManifest)
	mux.HandleFunc("/internal/events", s.handleEvent)
	return mux
}

func (s *Server) handleManifest(w http.ResponseWriter, _ *http.Request) {
	w.Header().Set("Content-Type", "application/json")
	_, _ = w.Write(s.manifest)
}

func (s *Server) handleEvent(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodPost {
		http.Error(w, "method not allowed", http.StatusMethodNotAllowed)
		return
	}
	body, err := io.ReadAll(io.LimitReader(r.Body, 1<<20))
	if err != nil {
		http.Error(w, "bad body", http.StatusBadRequest)
		return
	}

	eventID := r.Header.Get("X-Base-Event-Id")
	eventType := r.Header.Get("X-Base-Event-Type")
	timestamp := r.Header.Get("X-Base-Timestamp")
	nonce := r.Header.Get("X-Base-Nonce")
	keyID := r.Header.Get("X-Base-Key-Id")
	signature := r.Header.Get("X-Base-Signature")
	if eventID == "" || eventType == "" || timestamp == "" || nonce == "" || keyID == "" || signature == "" {
		http.Error(w, "missing context headers", http.StatusUnauthorized)
		return
	}

	secret, ok := s.keys[keyID]
	if !ok {
		http.Error(w, "unknown key", http.StatusUnauthorized)
		return
	}
	ts, err := strconv.ParseInt(timestamp, 10, 64)
	if err != nil {
		http.Error(w, "bad timestamp", http.StatusUnauthorized)
		return
	}
	now := time.Now()
	if delta := now.Sub(time.Unix(ts, 0)); delta > maxClockSkew || delta < -maxClockSkew {
		http.Error(w, "timestamp outside window", http.StatusUnauthorized)
		return
	}

	expected := SignEvent(secret, eventID, eventType, timestamp, nonce, body)
	if !hmac.Equal([]byte(expected), []byte(strings.TrimPrefix(signature, "v1="))) {
		http.Error(w, "bad signature", http.StatusUnauthorized)
		return
	}

	now = time.Now()
	s.mu.Lock()
	defer s.mu.Unlock()
	for id, at := range s.seenNonces {
		if now.Sub(at) > nonceWindow {
			delete(s.seenNonces, id)
		}
	}
	if _, used := s.seenNonces[nonce]; used {
		http.Error(w, "nonce replayed", http.StatusUnauthorized)
		return
	}
	s.seenNonces[nonce] = now
	for id, at := range s.seenEvents {
		if now.Sub(at) > eventWindow {
			delete(s.seenEvents, id)
		}
	}
	if _, duplicate := s.seenEvents[eventID]; duplicate {
		w.WriteHeader(http.StatusAccepted)
		return
	}
	s.seenEvents[eventID] = now
	s.handled++
	log.Printf("event applied: id=%s type=%s", eventID, eventType)
	w.WriteHeader(http.StatusAccepted)
}

// SignEvent 生成契约 §9.10 的事件签名（hex）。
func SignEvent(secret []byte, eventID, eventType, timestamp, nonce string, body []byte) string {
	bodyHash := sha256.Sum256(body)
	canonical := fmt.Sprintf(
		"BASE-EVENT-V1\nPOST\n/internal/events\n%s\n%s\n%s\n%s\n%s",
		eventID, eventType, timestamp, nonce, hex.EncodeToString(bodyHash[:]),
	)
	mac := hmac.New(sha256.New, secret)
	_, _ = mac.Write([]byte(canonical))
	return hex.EncodeToString(mac.Sum(nil))
}

// FetchEffectiveConfig 演示平台查询接口（服务令牌；不要用用户 JWT）。
func FetchEffectiveConfig(baseURL, appID, tenantID, userID, serviceToken string) (map[string]any, error) {
	url := fmt.Sprintf("%s/api/config/apps/%s/users/%s?tenantId=%s", strings.TrimRight(baseURL, "/"), appID, userID, tenantID)
	req, err := http.NewRequest(http.MethodGet, url, nil)
	if err != nil {
		return nil, err
	}
	req.Header.Set("Authorization", "Bearer "+serviceToken)
	resp, err := (&http.Client{Timeout: 5 * time.Second}).Do(req)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return nil, fmt.Errorf("config query failed: %s", resp.Status)
	}
	var payload map[string]any
	if err := json.NewDecoder(resp.Body).Decode(&payload); err != nil {
		return nil, err
	}
	return payload, nil
}
