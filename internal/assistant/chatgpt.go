package assistant

import (
	"bufio"
	"bytes"
	"context"
	"encoding/json"
	"io"
	"net/http"
	"sort"
	"strings"
)

// ChatGPT talks to OpenAI's Responses API with the person's ChatGPT sign-in, in the way that route asks
// (developers.openai.com/siwc/token-sharing-open-source): nothing stored, always streamed, the whole chat
// sent each time, and the tools inside one namespace.
type ChatGPT struct {
	BaseURL string
	// Token gives the access token; stale is one that was just refused.
	Token  func(ctx context.Context, stale string) (string, error)
	Client *http.Client
}

const toolNamespace = "openglossa"

// responsesBody is the JSON sent for req: what the privacy panel shows.
func responsesBody(req Request) map[string]any {
	var instructions []string
	input := []map[string]any{}
	for _, m := range req.Messages {
		switch m.Role {
		case "system":
			instructions = append(instructions, m.Content)
		case "tool":
			input = append(input, map[string]any{"type": "function_call_output", "call_id": m.ToolCallID, "output": m.Content})
		default:
			if m.Content != "" {
				input = append(input, map[string]any{"role": m.Role, "content": m.Content})
			}
			for _, c := range m.ToolCalls {
				input = append(input, map[string]any{"type": "function_call", "call_id": c.ID, "namespace": toolNamespace, "name": c.Name, "arguments": c.Args})
			}
		}
	}
	body := map[string]any{"model": req.Model, "input": input, "store": false, "stream": true}
	if len(instructions) > 0 {
		body["instructions"] = strings.Join(instructions, "\n\n")
	}
	if len(req.Tools) > 0 {
		fns := make([]map[string]any, len(req.Tools))
		for i, t := range req.Tools {
			fns[i] = map[string]any{"type": "function", "name": t.Name, "description": t.Description, "parameters": t.Parameters, "strict": false}
		}
		body["tools"] = []map[string]any{{"type": "namespace", "name": toolNamespace, "description": "Read the person's Bible study library.", "tools": fns}}
	}
	return body
}

// do sends a signed request, renewing the sign-in once when it is refused.
func (c *ChatGPT) do(ctx context.Context, method, path string, body []byte) (*http.Response, error) {
	client := c.Client
	if client == nil {
		client = DefaultClient()
	}
	var stale string
	for {
		token, err := c.Token(ctx, stale)
		if err != nil {
			return nil, err
		}
		var rd io.Reader
		if body != nil {
			rd = bytes.NewReader(body)
		}
		req, err := http.NewRequestWithContext(ctx, method, strings.TrimRight(c.BaseURL, "/")+path, rd)
		if err != nil {
			return nil, err
		}
		if body != nil {
			req.Header.Set("Content-Type", "application/json")
		}
		req.Header.Set("Authorization", "Bearer "+token)
		resp, err := client.Do(req)
		if err != nil {
			return nil, (&OpenAI{BaseURL: c.BaseURL}).netError(ctx, err)
		}
		if resp.StatusCode != http.StatusUnauthorized || stale != "" {
			return resp, nil
		}
		resp.Body.Close()
		stale = token
	}
}

// chatGPTError words a failure from its code, then its status.
func chatGPTError(status int, code, msg, model string) error {
	switch code {
	case "subscription_sharing_user_not_eligible":
		return &Error{Kind: "failed", Message: "Your ChatGPT account cannot be used by other apps. It needs ChatGPT Plus or Pro, and a workspace that allows it."}
	case "subscription_sharing_usage_limit_exceeded":
		return &Error{Kind: "rate_limited", Message: "You have reached a ChatGPT usage limit. See Settings → Usage in ChatGPT."}
	case "subscription_sharing_usage_unavailable", "subscription_sharing_user_unavailable":
		return &Error{Kind: "rate_limited", Message: "ChatGPT cannot take requests just now. Wait a minute and try again."}
	}
	switch status {
	case http.StatusUnauthorized:
		return errSignedOut
	case http.StatusForbidden:
		return &Error{Kind: "failed", Message: "ChatGPT refused the request. Your account, workspace or region may not allow it."}
	}
	return classify(status, msg, model)
}

func (c *ChatGPT) failure(resp *http.Response, model string) error {
	b, _ := io.ReadAll(io.LimitReader(resp.Body, 64<<10))
	var body struct {
		Error struct {
			Code    string `json:"code"`
			Message string `json:"message"`
		} `json:"error"`
		Detail string `json:"detail"`
	}
	_ = json.Unmarshal(b, &body)
	msg := body.Error.Message
	if msg == "" {
		msg = body.Detail
	}
	return chatGPTError(resp.StatusCode, body.Error.Code, msg, model)
}

type responsesEvent struct {
	Type    string `json:"type"`
	Delta   string `json:"delta"`
	Code    string `json:"code"`
	Message string `json:"message"`
	Item    struct {
		Type      string `json:"type"`
		CallID    string `json:"call_id"`
		Name      string `json:"name"`
		Arguments string `json:"arguments"`
	} `json:"item"`
	Response struct {
		Error struct {
			Code    string `json:"code"`
			Message string `json:"message"`
		} `json:"error"`
	} `json:"response"`
}

func (c *ChatGPT) Stream(ctx context.Context, req Request, onText func(string)) (Turn, error) {
	raw, err := json.Marshal(responsesBody(req))
	if err != nil {
		return Turn{}, err
	}
	resp, err := c.do(ctx, http.MethodPost, "/responses", raw)
	if err != nil {
		return Turn{}, err
	}
	defer resp.Body.Close()
	if resp.StatusCode/100 != 2 {
		return Turn{}, c.failure(resp, req.Model)
	}
	var turn Turn
	var text strings.Builder
	sc := bufio.NewScanner(resp.Body)
	sc.Buffer(make([]byte, 64<<10), 16<<20)
	for sc.Scan() {
		data, ok := strings.CutPrefix(sc.Text(), "data:")
		var e responsesEvent
		if !ok || json.Unmarshal([]byte(strings.TrimSpace(data)), &e) != nil {
			continue
		}
		switch e.Type {
		case "response.output_text.delta":
			text.WriteString(e.Delta)
			if onText != nil && e.Delta != "" {
				onText(e.Delta)
			}
		case "response.output_item.done":
			if e.Item.Type == "function_call" {
				args := e.Item.Arguments
				if strings.TrimSpace(args) == "" {
					args = "{}"
				}
				turn.ToolCalls = append(turn.ToolCalls, ToolCall{ID: e.Item.CallID, Name: e.Item.Name, Args: args})
			}
		case "response.completed": // the only event that means it worked
			turn.Text = text.String()
			return turn, nil
		case "response.failed":
			return Turn{}, chatGPTError(0, e.Response.Error.Code, e.Response.Error.Message, req.Model)
		case "error":
			return Turn{}, chatGPTError(0, e.Code, e.Message, req.Model)
		case "response.incomplete":
			return Turn{}, &Error{Kind: "failed", Message: "ChatGPT stopped before the reply was finished."}
		}
	}
	if err := sc.Err(); err != nil {
		return Turn{}, (&OpenAI{BaseURL: c.BaseURL}).netError(ctx, err)
	}
	return Turn{}, &Error{Kind: "no_connection", Message: "The reply from ChatGPT broke off."}
}

// Models lists the models the signed-in account offers.
func (c *ChatGPT) Models(ctx context.Context) ([]string, error) {
	resp, err := c.do(ctx, http.MethodGet, "/models", nil)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	if resp.StatusCode/100 != 2 {
		return nil, c.failure(resp, "")
	}
	var list struct {
		Models []struct {
			Slug       string `json:"slug"`
			Visibility string `json:"visibility"`
		} `json:"models"`
	}
	if err := json.NewDecoder(io.LimitReader(resp.Body, 16<<20)).Decode(&list); err != nil {
		return nil, &Error{Kind: "failed", Message: "ChatGPT sent a model list OpenGlossa could not read."}
	}
	out := []string{}
	for _, m := range list.Models {
		if m.Visibility == "list" && m.Slug != "" {
			out = append(out, m.Slug)
		}
	}
	sort.Strings(out)
	return out, nil
}
