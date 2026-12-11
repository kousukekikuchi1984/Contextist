(define-entity Agent
  (:field [agent/iri String {:required true}]))
(define-entity Evidence
  (:field [evidence/iri String {:required true}]))
(define-entity DecisionActivity
  (:field [decision-activity/iri String {:required true}])
  (:field [decision-activity/associated-with Agent {:required true}])
  (:field [decision-activity/used Evidence {:required true}]))
(define-entity DecisionRecord
  (:field [decision-record/iri String {:required true}])
  (:field [decision-record/generated-by DecisionActivity {:required true}])
  (:field [decision-record/authorized-by Agent {:required true}]))

(define-datalog-query decision-provenance
  (:query {:find ["?decision" "?activity" "?agent" "?evidence" "?authorizer"]
           :where [["?record" ":decision-record/iri" "?decision"]
                   ["?record" ":decision-record/generated-by" "?run"]
                   ["?run" ":decision-activity/iri" "?activity"]
                   ["?run" ":decision-activity/associated-with" "?performer"]
                   ["?performer" ":agent/iri" "?agent"]
                   ["?run" ":decision-activity/used" "?input"]
                   ["?input" ":evidence/iri" "?evidence"]
                   ["?record" ":decision-record/authorized-by" "?approver"]
                   ["?approver" ":agent/iri" "?authorizer"]]}))
