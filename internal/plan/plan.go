// Package plan makes and follows reading plans: ready-made ones built from simple rules, plans of
// the user's own, and the day-by-day record of what has been read. The plans are made and read by
// the Rust core (core/src/commands/plan.rs); this package describes the commands to the app.
package plan

import (
	"context"
	"encoding/json"
	"fmt"
	"time"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/store"
	"github.com/Perlsowisdom/glossa/internal/verse"
)

const dateLayout = "2006-01-02"

// Register adds the reading plan commands to r.
func Register(r *command.Registry) { register(r, &service{reg: r, today: localToday}) }

func register(r *command.Registry, s *service) {
	r.Add(
		command.Define("plan.templates", "List the ready-made reading plans and the rule each is built from.", false, templatesCmd),
		command.Define("plan.create", "Start a reading plan from a ready-made one or from books, ranges and days of your own.", true, s.create),
		command.Define("plan.list", "List reading plans with days done, days left and the expected finish.", false, s.list),
		command.Define("plan.today", "Show today's reading for each plan, and the days missed if a plan has fallen behind.", false, s.todayCmd),
		command.Define("plan.days", "List every day of a plan with its readings and whether it is done.", false, s.daysCmd),
		command.Define("plan.mark", "Mark days of a plan as read. With no day given, today's reading, or else the first one not yet read.", true, s.mark),
		command.Define("plan.unmark", "Mark a day of a plan as not read.", true, s.unmark),
		command.Define("plan.reschedule", "Spread the days not yet read over the coming days, starting today.", true, s.reschedule),
		command.Define("plan.delete", "Delete a reading plan. It waits in the bin (bin.list) until restored or deleted for good.", true, s.delete),
	)
}

type service struct {
	reg   *command.Registry
	today func() string // the local date, YYYY-MM-DD; tests replace it
}

func localToday() string { return time.Now().Format(dateLayout) }

func needStore(env *command.Env) error {
	if env.Store == nil {
		return command.Errorf("unavailable", "no library is open")
	}
	return nil
}

// read and write run a command in the Rust core.
func read[T any](ctx context.Context, env *command.Env, name string, params any) (T, error) {
	if err := needStore(env); err != nil {
		var none T
		return none, err
	}
	return store.Read[T](ctx, env.Store, name, params)
}

func write[T any](ctx context.Context, env *command.Env, name string, params any) (T, error) {
	if err := needStore(env); err != nil {
		var none T
		return none, err
	}
	return store.Write[T](ctx, env.Store, name, params)
}

// Reading is one thing to read on one day: a passage of the Bible or a section of a library book.
type Reading struct {
	Ref     string   `json:"ref" desc:"What to read, in words: \"Genesis 1-3\" or \"Grace, section 4\""`
	OSIS    string   `json:"osis,omitempty" desc:"A Bible passage as a reference verse.parse and bible.read accept"`
	Start   verse.ID `json:"start,omitempty" desc:"First verse of a Bible passage"`
	End     verse.ID `json:"end,omitempty" desc:"Last verse of a Bible passage"`
	ItemID  string   `json:"item_id,omitempty" desc:"The library book, for a book reading"`
	Section int      `json:"section,omitempty" desc:"The section of that book"`
	Title   string   `json:"title,omitempty" desc:"The book's title"`
	Verses  int      `json:"verses,omitempty" desc:"How many verses the passage has"`
}

// Template is a ready-made plan. Each is built from a simple rule over the books of the Bible,
// not copied from any published plan (docs/plans.md).
type Template struct {
	ID          string `json:"id"`
	Name        string `json:"name"`
	Description string `json:"description"`
	Days        int    `json:"days" desc:"How many reading days the plan has"`
	Rule        string `json:"rule" desc:"How the readings are made"`
}

// Day is one day of a plan.
type Day struct {
	Day         int       `json:"day" desc:"The day's number in the plan, from 1"`
	Date        string    `json:"date" desc:"The day it is scheduled for, YYYY-MM-DD"`
	Readings    []Reading `json:"readings"`
	Done        bool      `json:"done"`
	CompletedAt int64     `json:"completed_at,omitempty"`
}

// Plan is a reading plan with its progress.
type Plan struct {
	ID        string   `json:"id"`
	Name      string   `json:"name"`
	Template  string   `json:"template,omitempty"`
	StartDate string   `json:"start_date"`
	Weekdays  []string `json:"weekdays" desc:"The days of the week it is read on"`
	Days      int      `json:"days" desc:"Days in the plan"`
	DaysDone  int      `json:"days_done"`
	DaysLeft  int      `json:"days_left"`
	Behind    int      `json:"behind" desc:"Days whose date has passed without being read"`
	Finish    string   `json:"finish,omitempty" desc:"Expected finish date; when behind, the date if reading carries on from today"`
	Finished  bool     `json:"finished"`
}

// BookPart is some sections of a library book.
type BookPart struct {
	ItemID string `json:"item_id" required:"true" desc:"The library book"`
	From   int    `json:"from,omitempty" desc:"First section (default 1)"`
	To     int    `json:"to,omitempty" desc:"Last section (default: the last one)"`
}

// ManualDay is one day of a plan written by hand.
type ManualDay struct {
	Date  string     `json:"date,omitempty" desc:"The day it is for, YYYY-MM-DD, for a plan on set dates such as a lectionary. Give it on every day or none"`
	Refs  []string   `json:"refs,omitempty" desc:"Bible passages to read that day, e.g. [\"Rom 1-3\", \"Ps 23\"]"`
	Books []BookPart `json:"books,omitempty" desc:"Sections of library books to read that day"`
}

type CreateParams struct {
	Template string      `json:"template,omitempty" desc:"A ready-made plan from plan.templates"`
	Name     string      `json:"name,omitempty" desc:"The plan's name; defaults to the template's name"`
	Start    string      `json:"start,omitempty" desc:"First day to read, YYYY-MM-DD; default today"`
	Ranges   []string    `json:"ranges,omitempty" desc:"For your own plan: books or passages to read in order, e.g. [\"Mark\", \"Rom 1-8\", \"Gen-Deut\"]"`
	Books    []BookPart  `json:"books,omitempty" desc:"For your own plan: sections of library books, read after the passages"`
	Manual   []ManualDay `json:"manual,omitempty" desc:"Instead of ranges: list the days by hand, one entry per day"`
	Days     int         `json:"days,omitempty" desc:"How many reading days to spread the readings over"`
	End      string      `json:"end,omitempty" desc:"Or the last day, YYYY-MM-DD; the readings are spread over the reading days up to it"`
	Weekdays []string    `json:"weekdays,omitempty" desc:"Days of the week to read on, e.g. [\"mon\",\"tue\",\"wed\",\"thu\",\"fri\"]; default every day"`
}

type ListParams struct {
	Date string `json:"date,omitempty" desc:"Count as of this day instead of today, YYYY-MM-DD"`
}

type PlanParams struct {
	PlanID string `json:"plan_id" required:"true" desc:"The plan, from plan.list"`
}

// Today is where one plan stands on a day.
type Today struct {
	Plan   Plan   `json:"plan"`
	Date   string `json:"date"`
	Status string `json:"status" enum:"today,done_for_today,rest,upcoming,behind,finished" desc:"today: a reading is due; done_for_today: today's reading is read; rest: nothing is scheduled today; upcoming: the plan has not started; behind: days were missed; finished"`
	Today  *Day   `json:"today,omitempty" desc:"The reading scheduled for today"`
	Next   *Day   `json:"next,omitempty" desc:"The next day not yet read, when today has no reading to do"`
	Missed []Day  `json:"missed" desc:"Days before today that were not read, oldest first (the ones to catch up)"`
}

type TodayParams struct {
	PlanID string `json:"plan_id,omitempty" desc:"Only this plan; otherwise every plan not yet finished"`
	Date   string `json:"date,omitempty" desc:"Show as of this day instead of today, YYYY-MM-DD"`
}

type MarkParams struct {
	PlanID string `json:"plan_id" required:"true" desc:"The plan, from plan.list"`
	Days   []int  `json:"days,omitempty" desc:"Day numbers to mark; omit for today's reading, or the first day not yet read"`
	Date   string `json:"date,omitempty" desc:"Treat this as today, YYYY-MM-DD"`
}

type UnmarkParams struct {
	PlanID string `json:"plan_id" required:"true" desc:"The plan, from plan.list"`
	Day    int    `json:"day" required:"true" desc:"The day number to mark as not read"`
}

type RescheduleParams struct {
	PlanID string `json:"plan_id" required:"true" desc:"The plan, from plan.list"`
	From   string `json:"from,omitempty" desc:"First day to read again, YYYY-MM-DD; default today"`
}

type IDParams struct {
	ID string `json:"id" required:"true" desc:"The plan, from plan.list"`
}

func templatesCmd(context.Context, *command.Env, struct{}) ([]Template, error) {
	return store.Pure[[]Template]("plan.templates", nil)
}

func (s *service) create(ctx context.Context, env *command.Env, p CreateParams) (Plan, error) {
	if err := needStore(env); err != nil {
		return Plan{}, err
	}
	if p.Template == "" {
		if err := s.lastSections(ctx, env, &p); err != nil {
			return Plan{}, err
		}
	}
	return write[Plan](ctx, env, "plan.create", struct {
		CreateParams
		Today string `json:"today"`
	}{p, s.today()})
}

// lastSections gives every book part without a last section the book's own, which only the reader
// knows until it moves to the core.
func (s *service) lastSections(ctx context.Context, env *command.Env, p *CreateParams) error {
	fill := func(parts []BookPart) error {
		for i := range parts {
			if parts[i].To != 0 {
				continue
			}
			res, err := s.reg.Run(ctx, env, "book.open", json.RawMessage(fmt.Sprintf(`{"item_id":%q}`, parts[i].ItemID)))
			if err != nil {
				return err
			}
			b, err := json.Marshal(res)
			if err != nil {
				return err
			}
			var o struct {
				Sections int `json:"sections"`
			}
			if err := json.Unmarshal(b, &o); err != nil {
				return err
			}
			parts[i].To = o.Sections
		}
		return nil
	}
	if err := fill(p.Books); err != nil {
		return err
	}
	for i := range p.Manual {
		if err := fill(p.Manual[i].Books); err != nil {
			return err
		}
	}
	return nil
}

func (s *service) list(ctx context.Context, env *command.Env, p ListParams) ([]Plan, error) {
	return read[[]Plan](ctx, env, "plan.list", struct {
		ListParams
		Today string `json:"today"`
	}{p, s.today()})
}

func (s *service) daysCmd(ctx context.Context, env *command.Env, p PlanParams) ([]Day, error) {
	return read[[]Day](ctx, env, "plan.days", struct {
		PlanParams
		Today string `json:"today"`
	}{p, s.today()})
}

func (s *service) todayCmd(ctx context.Context, env *command.Env, p TodayParams) ([]Today, error) {
	return read[[]Today](ctx, env, "plan.today", struct {
		TodayParams
		Today string `json:"today"`
	}{p, s.today()})
}

func (s *service) mark(ctx context.Context, env *command.Env, p MarkParams) (Plan, error) {
	return write[Plan](ctx, env, "plan.mark", struct {
		MarkParams
		Today string `json:"today"`
	}{p, s.today()})
}

func (s *service) unmark(ctx context.Context, env *command.Env, p UnmarkParams) (Plan, error) {
	return write[Plan](ctx, env, "plan.unmark", struct {
		UnmarkParams
		Today string `json:"today"`
	}{p, s.today()})
}

func (s *service) reschedule(ctx context.Context, env *command.Env, p RescheduleParams) (Plan, error) {
	return write[Plan](ctx, env, "plan.reschedule", struct {
		RescheduleParams
		Today string `json:"today"`
	}{p, s.today()})
}

func (s *service) delete(ctx context.Context, env *command.Env, p IDParams) (struct{}, error) {
	return write[struct{}](ctx, env, "plan.delete", struct {
		IDParams
		Today string `json:"today"`
	}{p, s.today()})
}
