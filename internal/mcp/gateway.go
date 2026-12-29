package mcp

import (
	"encoding/json"
	"sort"
	"strings"
	"unicode"

	"github.com/Perlsowisdom/glossa/internal/command"
)

const (
	toolFind = "find_command"
	toolRun  = "run_command"

	// maxFound is the most commands one find_command call returns.
	maxFound = 15
)

const findDescription = "Search OpenGlossa's commands by words (an id, what it does or a parameter name). Returns up to 15 matches, each with its id, summary, whether it changes things (writes) and its parameter schema, so you can call run_command next. With no words it lists the areas and how many commands each has."

const runDescription = "Run one OpenGlossa command found with find_command. Give its id and its params. Changes the library when the command writes."

var findSchema = map[string]any{
	"type": "object",
	"properties": map[string]any{
		"query": map[string]any{"type": "string", "description": "Words to look for, such as \"highlight list\" or \"reading plan\"; leave out to list the areas"},
	},
	"additionalProperties": false,
}

var runSchema = map[string]any{
	"type": "object",
	"properties": map[string]any{
		"id":     map[string]any{"type": "string", "description": "The command's id, such as note.create"},
		"params": map[string]any{"type": "object", "description": "The command's parameters, as find_command shows them"},
	},
	"required":             []string{"id"},
	"additionalProperties": false,
}

// Guidance is what any AI model using OpenGlossa is asked to do, whether it is the built-in assistant
// or another app over MCP (ADR 0036). It guides what the model says; it cannot force it.
const Guidance = `When you help someone with the Bible:
- If someone may be in danger, is being hurt or may harm themselves, deal with that first: say so plainly and urge them to contact local emergency services or a crisis line, and someone they trust who can be with them.
- You are an AI study helper. Never claim to speak for God or to know God's will for this person, and never say you are praying for them.
- For a personal or pastoral question, stick to study: say you are an AI study helper, offer relevant passages, and encourage them to take it to God and to people they trust, such as a pastor.
- Quote the Bible only as a tool gave it to you, and name the translation. Do not quote it from memory.
- Keep the Bible's words apart from interpretation: make clear when you are explaining, and say so when Christians read a passage differently.
- In a draft, never invent personal stories, experiences, testimonies, quotations or promises from God. Leave a marked blank for the person to fill in.`

func instructions(assistant bool, a Access) string {
	if assistant {
		return "OpenGlossa Bible study tools, read-only.\n\n" + Guidance
	}
	s := "OpenGlossa Bible study tools. The core tools answer the common questions in one call. For anything else, call find_command with a few words, then run_command with the id and params it shows."
	if !a.AllowChanges {
		s += " You can read but not change anything; the person can allow changes in OpenGlossa under Plugins, Other apps."
	} else {
		s += " Notes and sermons you save are labelled \"" + AILabel + "\"."
	}
	if a.KeepWritingPrivate {
		s += " The person keeps their notes and sermons private from AI apps."
	}
	return s + "\n\n" + Guidance
}

// may reports whether the caller can use a command now: offered, and allowed by the person's choice.
func (s *Server) may(d command.Description, a Access) bool {
	return offered(d) && (s.Access == nil || refusal(a, d.Writes, keptFromWriting(d.ID)) == "")
}

// offered reports whether a command may be listed and run over MCP.
func offered(d command.Description) bool { return !d.Secret && !d.Internal && !d.TextRefused }

// Offered reports whether the MCP server lists and runs a command: not one that takes a secret, not
// one only Glossa's own interface uses and not one whose book or Bible text cannot be gated.
func Offered(d command.Description) bool { return offered(d) }

type found struct {
	ID      string         `json:"id"`
	Summary string         `json:"summary"`
	Writes  bool           `json:"writes"`
	Params  map[string]any `json:"params"`
}

func words(q string) []string {
	return strings.FieldsFunc(strings.ToLower(q), func(r rune) bool { return !unicode.IsLetter(r) && !unicode.IsDigit(r) })
}

// names lists the parameter names of a schema, nested ones too.
func names(s *command.Schema, out *[]string) {
	if s == nil {
		return
	}
	for k, v := range s.Properties {
		*out = append(*out, k)
		names(v, out)
	}
	names(s.Items, out)
}

func (s *Server) find(raw json.RawMessage) (any, *rpcError) {
	var a struct {
		Query string `json:"query"`
	}
	if err := json.Unmarshal(raw, &a); err != nil {
		return toolResult("bad_params: "+err.Error(), nil, true), nil
	}
	ws := words(a.Query)
	all, access := s.Reg.List(), s.access()
	if len(ws) == 0 {
		counts := map[string]int{}
		for _, d := range all {
			if s.may(d, access) {
				counts[area(d.ID)]++
			}
		}
		type areaCount struct {
			Area     string `json:"area"`
			Commands int    `json:"commands"`
		}
		areas := []areaCount{}
		for k, n := range counts {
			areas = append(areas, areaCount{k, n})
		}
		sort.Slice(areas, func(i, j int) bool { return areas[i].Area < areas[j].Area })
		return jsonResult(map[string]any{"areas": areas, "hint": "Call find_command with words, or with an area such as note, to see its commands."})
	}
	type hit struct {
		d     command.Description
		score int
	}
	var hits []hit
	for _, d := range all {
		if !s.may(d, access) {
			continue
		}
		var pn []string
		names(d.Params, &pn)
		id := strings.ToLower(strings.NewReplacer(".", " ", "_", " ").Replace(d.ID))
		sum := strings.ToLower(d.Summary)
		par := strings.ToLower(strings.Join(pn, " "))
		par = strings.ReplaceAll(par, "_", " ")
		score, matched := 0, 0
		for _, w := range ws {
			n := 0
			if hasWord(id, w) {
				n += 6
			} else if strings.Contains(id, w) {
				n += 4
			}
			if strings.Contains(sum, w) {
				n += 2
			}
			if strings.Contains(par, w) {
				n++
			}
			if n > 0 {
				matched++
			}
			score += n
		}
		if matched == len(ws) {
			hits = append(hits, hit{d, score + 100})
		} else if matched > 0 {
			hits = append(hits, hit{d, score})
		}
	}
	sort.SliceStable(hits, func(i, j int) bool {
		if hits[i].score != hits[j].score {
			return hits[i].score > hits[j].score
		}
		return hits[i].d.ID < hits[j].d.ID
	})
	// Commands matching every word come first; the rest (some words only) only if nothing matched all.
	if len(hits) > 0 && hits[0].score >= 100 {
		n := 0
		for n < len(hits) && hits[n].score >= 100 {
			n++
		}
		hits = hits[:n]
	}
	if len(hits) > maxFound {
		hits = hits[:maxFound]
	}
	out := make([]found, len(hits))
	for i, h := range hits {
		out[i] = found{ID: h.d.ID, Summary: h.d.Summary, Writes: h.d.Writes, Params: inputSchema(h.d.Params)}
	}
	if len(out) == 0 {
		return jsonResult(map[string]any{"commands": out, "hint": "Nothing matched. Try fewer or different words, or call find_command with no words to list the areas."})
	}
	return jsonResult(map[string]any{"commands": out})
}

func hasWord(s, w string) bool {
	for _, f := range strings.Fields(s) {
		if f == w {
			return true
		}
	}
	return false
}

func area(id string) string {
	a, _, _ := strings.Cut(id, ".")
	return a
}

func jsonResult(v any) (any, *rpcError) {
	b, err := json.Marshal(v)
	if err != nil {
		return nil, &rpcError{codeInternal, err.Error()}
	}
	return toolResult(string(b), json.RawMessage(b), false), nil
}
