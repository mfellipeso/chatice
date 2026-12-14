// Package repository is the SQL layer: tables, queries and row mapping, no business rules.
package repository

import (
	"context"
	"database/sql"
	"fmt"
	"math"
	"strconv"
	"strings"

	"chatice/src/internal/domain"
)

// Kind is how a column is exposed.
type Kind int

const (
	Text Kind = iota
	Int
	Money
	Bool
	// Stamp is a nullable date read as a flag: true when set (e.g. paid_at); writing true stamps today.
	Stamp
)

// Col maps a public field to a column or SQL expression.
type Col struct {
	Field    string
	Expr     string
	Kind     Kind
	Writable bool
}

// Resource is the whitelist of what a table exposes, searches, filters and sorts on.
// Field, sort and filter names are checked against it; input never reaches SQL as text.
type Resource struct {
	Table       string
	Cols        []Col
	Search      []string
	Filters     map[string]string
	DefaultSort string
	// Scope is the SQL condition on the rows this resource sees.
	Scope string
	// Fixed columns are set on every insert, as SQL literals.
	Fixed map[string]string
}

func (r *Resource) col(field string) (Col, error) {
	for _, c := range r.Cols {
		if c.Field == field {
			return c, nil
		}
	}

	return Col{}, fmt.Errorf("unknown field: %s", field)
}

func selectExpr(c Col) string {
	switch c.Kind {
	case Money:
		return c.Expr + " / 100.0 AS " + c.Field
	case Stamp:
		return "(" + c.Expr + " IS NOT NULL) AS " + c.Field
	}

	return c.Expr + " AS " + c.Field
}

func toSQL(kind Kind, v any) (any, error) {
	if v == nil {
		return nil, nil
	}
	switch kind {
	case Money:
		if n, ok := v.(float64); ok {
			return domain.Cents(n), nil
		}
	case Bool:
		if b, ok := v.(bool); ok {
			return b, nil
		}
	case Stamp:
		if b, ok := v.(bool); ok {
			if b {
				return domain.Today(), nil
			}

			return nil, nil
		}
	case Int:
		if n, ok := v.(float64); ok && n == math.Trunc(n) {
			return int64(n), nil
		}
	case Text:
		if s, ok := v.(string); ok {
			return s, nil
		}
	}
	if s, ok := v.(string); ok {
		return nil, fmt.Errorf("invalid value: %s", strconv.Quote(s))
	}

	return nil, fmt.Errorf("invalid value: %v", v)
}

// Household is the household's tables behind the resource whitelists.
type Household struct {
	db *sql.DB
}

func NewHousehold(db *sql.DB) *Household { return &Household{db: db} }

// rows reads every row of query as public fields of r.
func (h *Household) rows(ctx context.Context, r *Resource, query string, args ...any) ([]domain.Row, error) {
	result, err := h.db.QueryContext(ctx, query, args...)
	if err != nil {
		return nil, err
	}
	defer result.Close()
	names, err := result.Columns()
	if err != nil {
		return nil, err
	}
	kinds := make([]Kind, len(names))
	for i, name := range names {
		if c, err := r.col(name); err == nil {
			kinds[i] = c.Kind
		}
	}
	out := []domain.Row{}
	for result.Next() {
		values := make([]any, len(names))
		pointers := make([]any, len(names))
		for i := range values {
			pointers[i] = &values[i]
		}
		if err := result.Scan(pointers...); err != nil {
			return nil, err
		}
		row := domain.Row{}
		for i, name := range names {
			row[name] = value(values[i], kinds[i])
		}
		out = append(out, row)
	}

	return out, result.Err()
}

func value(v any, kind Kind) any {
	switch v := v.(type) {
	case int64:
		if kind == Bool || kind == Stamp {
			return v != 0
		}
	case []byte:
		return string(v)
	}

	return v
}

// List runs the shared list query: search, filters, fields, sort and pagination.
func (h *Household) List(ctx context.Context, r *Resource, q domain.ListQuery) (domain.Page, error) {
	var selects []string
	if q.Fields != nil && strings.TrimSpace(*q.Fields) != "" {
		for field := range strings.SplitSeq(*q.Fields, ",") {
			c, err := r.col(strings.TrimSpace(field))
			if err != nil {
				return domain.Page{}, err
			}
			selects = append(selects, selectExpr(c))
		}
	} else {
		for _, c := range r.Cols {
			selects = append(selects, selectExpr(c))
		}
	}

	wheres := []string{"(" + r.Scope + ")"}
	var args []any
	if q.Search != nil && *q.Search != "" {
		var like []string
		for _, column := range r.Search {
			like = append(like, column+" LIKE ?")
			args = append(args, "%"+*q.Search+"%")
		}
		wheres = append(wheres, "("+strings.Join(like, " OR ")+")")
	}
	for _, f := range []struct {
		name  string
		value any
	}{
		{"month", q.Month}, {"person", q.Person}, {"category", q.Category}, {"done", q.Done},
		{"status", q.Status}, {"list_id", q.ListID}, {"id", q.ID}, {"card_id", q.CardID},
		{"paid", q.Paid}, {"type", q.Type},
	} {
		v := deref(f.value)
		if v == nil {
			continue
		}
		column, ok := r.Filters[f.name]
		if !ok {
			return domain.Page{}, fmt.Errorf("unsupported filter: %s", f.name)
		}
		// Text filters take several values, comma-separated: "food,home" is food or home.
		if s, ok := v.(string); ok && strings.Contains(s, ",") {
			var marks []string
			for part := range strings.SplitSeq(s, ",") {
				if part = strings.TrimSpace(part); part != "" {
					marks = append(marks, "?")
					args = append(args, part)
				}
			}
			if len(marks) == 0 {
				marks = []string{"NULL"} // only commas: no value, so nothing matches
			}
			wheres = append(wheres, column+" IN ("+strings.Join(marks, ", ")+")")

			continue
		}
		wheres = append(wheres, column+" = ?")
		args = append(args, v)
	}

	sort := r.DefaultSort
	if q.Sort != nil {
		sort = *q.Sort
	}
	var order []string
	for key := range strings.SplitSeq(sort, ",") {
		key = strings.TrimSpace(key)
		field, direction := key, "ASC"
		if rest, ok := strings.CutPrefix(key, "-"); ok {
			field, direction = rest, "DESC"
		}
		c, err := r.col(field)
		if err != nil {
			return domain.Page{}, err
		}
		nocase := ""
		if c.Kind == Text {
			nocase = " COLLATE NOCASE"
		}
		order = append(order, c.Expr+nocase+" "+direction)
	}

	page := max(orDefault(q.Page, 1), 1)
	perPage := min(max(orDefault(q.PerPage, 20), 1), 100)
	where := strings.Join(wheres, " AND ")
	var total int64
	if err := h.db.QueryRowContext(ctx, "SELECT COUNT(*) FROM "+r.Table+" WHERE "+where, args...).Scan(&total); err != nil {
		return domain.Page{}, err
	}
	query := fmt.Sprintf("SELECT %s FROM %s WHERE %s ORDER BY %s, id LIMIT %d OFFSET %d",
		strings.Join(selects, ", "), r.Table, where, strings.Join(order, ", "), perPage, (page-1)*perPage)
	data, err := h.rows(ctx, r, query, args...)

	return domain.Page{Data: data, Page: page, PerPage: perPage, Total: total}, err
}

func deref(v any) any {
	switch v := v.(type) {
	case *string:
		if v != nil {
			return *v
		}
	case *bool:
		if v != nil {
			return *v
		}
	case *int64:
		if v != nil {
			return *v
		}
	}

	return nil
}

func orDefault(v *int64, fallback int64) int64 {
	if v == nil {
		return fallback
	}

	return *v
}

// Get reads one row of the resource.
func (h *Household) Get(ctx context.Context, r *Resource, id int64) (domain.Row, error) {
	var selects []string
	for _, c := range r.Cols {
		selects = append(selects, selectExpr(c))
	}
	found, err := h.rows(ctx, r, fmt.Sprintf("SELECT %s FROM %s WHERE id = ? AND (%s)", strings.Join(selects, ", "), r.Table, r.Scope), id)
	if err != nil {
		return nil, err
	}
	if len(found) == 0 {
		return nil, fmt.Errorf("%s %d %w", r.Table, id, domain.ErrNotFound)
	}

	return found[0], nil
}

// Insert stores the non-null fields of values; nulls fall back to the column defaults.
func (h *Household) Insert(ctx context.Context, r *Resource, values map[string]any) (domain.Row, error) {
	var columns, marks []string
	var args []any
	for field, v := range values {
		if v == nil {
			continue
		}
		c, err := r.col(field)
		if err != nil {
			return nil, err
		}
		arg, err := toSQL(c.Kind, v)
		if err != nil {
			return nil, err
		}
		columns = append(columns, c.Expr)
		marks = append(marks, "?")
		args = append(args, arg)
	}
	for column, literal := range r.Fixed {
		columns = append(columns, column)
		marks = append(marks, literal)
	}
	query := "INSERT INTO " + r.Table + " DEFAULT VALUES"
	if len(columns) > 0 {
		query = fmt.Sprintf("INSERT INTO %s (%s) VALUES (%s)", r.Table, strings.Join(columns, ", "), strings.Join(marks, ", "))
	}
	result, err := h.db.ExecContext(ctx, query, args...)
	if err != nil {
		return nil, err
	}
	id, err := result.LastInsertId()
	if err != nil {
		return nil, err
	}

	return h.Get(ctx, r, id)
}

// Update sets whitelisted, writable fields of one row.
func (h *Household) Update(ctx context.Context, r *Resource, u domain.Update) (domain.Row, error) {
	if len(u.Set) == 0 {
		return nil, fmt.Errorf("nothing to update")
	}
	var sets []string
	var args []any
	for field, v := range u.Set {
		c, err := r.col(field)
		if err != nil || !c.Writable {
			return nil, fmt.Errorf("field not writable: %s", field)
		}
		arg, err := toSQL(c.Kind, v)
		if err != nil {
			return nil, err
		}
		sets = append(sets, c.Expr+" = ?")
		args = append(args, arg)
	}
	result, err := h.db.ExecContext(ctx, fmt.Sprintf("UPDATE %s SET %s WHERE id = ? AND (%s)", r.Table, strings.Join(sets, ", "), r.Scope), append(args, u.ID)...)
	if err := affected(result, err, r, u.ID); err != nil {
		return nil, err
	}

	return h.Get(ctx, r, u.ID)
}

// Delete removes one row.
func (h *Household) Delete(ctx context.Context, r *Resource, id int64) error {
	result, err := h.db.ExecContext(ctx, fmt.Sprintf("DELETE FROM %s WHERE id = ? AND (%s)", r.Table, r.Scope), id)

	return affected(result, err, r, id)
}

func affected(result sql.Result, err error, r *Resource, id int64) error {
	if err != nil {
		return err
	}
	if n, err := result.RowsAffected(); err != nil || n == 0 {
		return fmt.Errorf("%s %d %w", r.Table, id, domain.ErrNotFound)
	}

	return nil
}
