package handler

import (
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"strconv"

	"chatice/src/internal/domain"
	"chatice/src/internal/service"
)

// The household API maps REST onto the tool registry, so the app, API clients, MCP and the
// agent share one set of checks:
//
//	GET    /api/{resource}?query            {resource}_list
//	POST   /api/{resource}                  {resource}_create
//	PATCH  /api/{resource}/{id}             {resource}_update {id, set: body}
//	DELETE /api/{resource}/{id}             {resource}_delete
//	PUT    /api/{resource}/{id}/months/{m}  mark a month paid: cards, income_sources, fixed_bills
//	POST   /api/pots/{id}/move              pots_move (negative amount takes money out)
//	GET    /api/overview|balance|report     the month views (?month=YYYY-MM)
//
// Replies: 200 (lists are {data, page, per_page, total}; writes {data}), 201 {data} with
// Location, 204 on delete; errors {errors: [..]}: 400 malformed, 401 signed out, 404 unknown
// resource or id, 409 not enough in a pot, 422 invalid.

func (s *server) householdRoutes(mux *http.ServeMux) {
	for _, view := range []string{"overview", "balance", "report"} {
		mux.HandleFunc("GET /api/"+view, s.view(view))
	}
	mux.HandleFunc("GET /api/{resource}", s.list)
	mux.HandleFunc("POST /api/{resource}", s.create)
	mux.HandleFunc("PATCH /api/{resource}/{id}", s.update)
	mux.HandleFunc("DELETE /api/{resource}/{id}", s.remove)
	mux.HandleFunc("PUT /api/{resource}/{id}/months/{month}", s.payMonth)
	mux.HandleFunc("POST /api/pots/{id}/move", s.movePot)
}

// call runs a tool as the caller; false after replying with its error.
func (s *server) call(w http.ResponseWriter, r *http.Request, tool string, args any) (any, bool) {
	if _, ok := s.caller(w, r); !ok {
		return nil, false
	}
	raw, err := json.Marshal(args)
	if err != nil {
		fail(w, http.StatusBadRequest, err.Error())

		return nil, false
	}
	out, err := s.Tools.Call(r.Context(), tool, raw)
	if err != nil {
		if errors.Is(err, service.ErrUnknownTool) {
			fail(w, http.StatusNotFound, "no route for "+r.PathValue("resource"))
		} else {
			failErr(w, err)
		}

		return nil, false
	}

	return out, true
}

// Query parameters that are numbers or flags; the rest are text.
var (
	intParams  = map[string]bool{"page": true, "per_page": true, "id": true, "list_id": true, "card_id": true}
	boolParams = map[string]bool{"done": true, "paid": true}
)

// queryArgs are a URL query as tool arguments; false after replying 400.
func queryArgs(w http.ResponseWriter, r *http.Request) (map[string]any, bool) {
	args := map[string]any{}
	for k, vs := range r.URL.Query() {
		v := vs[len(vs)-1]
		var err error
		switch {
		case intParams[k]:
			args[k], err = strconv.ParseInt(v, 10, 64)
		case boolParams[k]:
			args[k], err = strconv.ParseBool(v)
		default:
			args[k] = v
		}
		if err != nil {
			fail(w, http.StatusBadRequest, "invalid "+k)

			return nil, false
		}
	}

	return args, true
}

func (s *server) view(tool string) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		month := r.URL.Query().Get("month")
		if month == "" {
			month = domain.ThisMonth()
		}
		if out, ok := s.call(w, r, tool, map[string]any{"month": month}); ok {
			writeJSON(w, http.StatusOK, out)
		}
	}
}

func (s *server) list(w http.ResponseWriter, r *http.Request) {
	args, ok := queryArgs(w, r)
	if !ok {
		return
	}
	if out, ok := s.call(w, r, r.PathValue("resource")+"_list", args); ok {
		writeJSON(w, http.StatusOK, out)
	}
}

// data wraps a written row.
func data(v any) map[string]any { return map[string]any{"data": v} }

func (s *server) create(w http.ResponseWriter, r *http.Request) {
	var body map[string]any
	if !decode(w, r, &body) {
		return
	}
	resource := r.PathValue("resource")
	out, ok := s.call(w, r, resource+"_create", body)
	if !ok {
		return
	}
	if row, ok := out.(domain.Row); ok {
		w.Header().Set("Location", fmt.Sprintf("/api/%s/%v", resource, row["id"]))
	}
	writeJSON(w, http.StatusCreated, data(out))
}

// id is the path's {name} as a row id; false after replying 404.
func id(w http.ResponseWriter, r *http.Request, name string) (int64, bool) {
	n, err := strconv.ParseInt(r.PathValue(name), 10, 64)
	if err != nil {
		fail(w, http.StatusNotFound, "no such "+name)
	}

	return n, err == nil
}

func (s *server) update(w http.ResponseWriter, r *http.Request) {
	var set map[string]any
	rowID, ok := id(w, r, "id")
	if !ok || !decode(w, r, &set) {
		return
	}
	if out, ok := s.call(w, r, r.PathValue("resource")+"_update", map[string]any{"id": rowID, "set": set}); ok {
		writeJSON(w, http.StatusOK, data(out))
	}
}

func (s *server) remove(w http.ResponseWriter, r *http.Request) {
	rowID, ok := id(w, r, "id")
	if !ok {
		return
	}
	if _, ok := s.call(w, r, r.PathValue("resource")+"_delete", map[string]any{"id": rowID}); ok {
		w.WriteHeader(http.StatusNoContent)
	}
}

// monthTools mark one month of a resource paid.
var monthTools = map[string]string{"cards": "cards_pay", "income_sources": "incomes_receive", "fixed_bills": "fixed_bills_pay"}

func (s *server) payMonth(w http.ResponseWriter, r *http.Request) {
	tool, known := monthTools[r.PathValue("resource")]
	if !known {
		fail(w, http.StatusNotFound, "no months for "+r.PathValue("resource"))

		return
	}
	var in struct {
		Paid bool `json:"paid"`
	}
	rowID, ok := id(w, r, "id")
	if !ok || !decode(w, r, &in) {
		return
	}
	if out, ok := s.call(w, r, tool, map[string]any{"id": rowID, "month": r.PathValue("month"), "paid": in.Paid}); ok {
		writeJSON(w, http.StatusOK, data(out))
	}
}

func (s *server) movePot(w http.ResponseWriter, r *http.Request) {
	var in map[string]any
	potID, ok := id(w, r, "id")
	if !ok || !decode(w, r, &in) {
		return
	}
	in["pot_id"] = potID
	if out, ok := s.call(w, r, "pots_move", in); ok {
		writeJSON(w, http.StatusOK, data(out))
	}
}
