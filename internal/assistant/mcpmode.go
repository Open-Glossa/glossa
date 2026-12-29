package assistant

import (
	"context"
	"encoding/json"
	"github.com/Perlsowisdom/glossa/internal/appdir"
	"io"
	"strings"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/mcp"
)

// MCPTools are Tools as MCP tools, each running through gate. They are the only tools the MCP
// assistant mode offers: none writes, and the registry's other commands are not reachable.
func MCPTools(d *Deps) []mcp.Custom {
	ts := Tools()
	out := make([]mcp.Custom, len(ts))
	for i, t := range ts {
		name := t.Def.Name
		out[i] = mcp.Custom{
			Name: name, Description: t.Def.Description, InputSchema: t.Def.Parameters,
			Call: func(ctx context.Context, args json.RawMessage) (string, bool) {
				r := RunTool(ctx, d, name, string(args))
				return r.Content, strings.HasPrefix(r.Content, "Error: ")
			},
		}
	}
	return out
}

// ServeMCP serves the read-only assistant tools over MCP on in and out ("glossa mcp-assistant").
// The tools are for a command-line tool that sends what it reads to an online model, so the gate
// treats the reader as online: personal copies of books are withheld and quoting limits apply.
// GLOSSA_ASSISTANT_BIBLE names the Bible open in the Reader, if any.
//
// access is the person's choice for AI apps, nil when OpenGlossa's own assistant started the server.
func ServeMCP(ctx context.Context, reg *command.Registry, env *command.Env, version string, access func() mcp.Access, in io.Reader, out io.Writer) error {
	d := &Deps{Run: RegistryRunner(reg, env), Gate: NewGate(false, RegistryRunner(reg, env), env), Bible: appdir.Getenv("GLOSSA_ASSISTANT_BIBLE")}
	tools := MCPTools(d)
	for i := range tools {
		tools[i].Writing = writingTools[tools[i].Name]
	}
	s := &mcp.Server{Name: "glossa-assistant", Version: version, Only: tools, Access: access}
	return s.Serve(ctx, in, out)
}

// InAppArg follows mcp-assistant when OpenGlossa starts it for its own assistant (Claude Code or Codex),
// which the person's choices about other AI apps do not cover.
const InAppArg = "in-app"
