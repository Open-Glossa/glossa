package sqldriver

import "database/sql"

// Command runs one whole command of the Rust core (core/src/commands) on the connection under c,
// so that it is part of c's transaction if there is one. With a nil c the
// command gets no database. The request and reply are JSON.
func Command(c *sql.Conn, request []byte) (reply string, err error) {
	if c == nil {
		var none dbHandle
		return coreCommand(none, request), nil
	}
	err = c.Raw(func(dc any) error {
		reply = coreCommand(dc.(*conn).db, request)
		return nil
	})
	return reply, err
}
