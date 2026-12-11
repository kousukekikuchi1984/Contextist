(define-entity Work
  (:field [work/key String {:required true}])
  (:field [work/title String {:required true}]))
(define-entity Actor
  (:field [actor/name String {:required true}]))
(define-entity Objective
  (:field [objective/work Work {:required true}])
  (:field [objective/text String {:required true}]))
(define-entity Constraint
  (:field [constraint/work Work {:required true}])
  (:field [constraint/text String {:required true}]))
(define-entity Decision
  (:field [decision/work Work {:required true}])
  (:field [decision/text String {:required true}]))
(define-entity Evidence
  (:field [evidence/work Work {:required true}])
  (:field [evidence/source String {:required true}]))
(define-entity Proposal
  (:field [proposal/work Work {:required true}])
  (:field [proposal/text String {:required true}]))
(define-entity Observation
  (:field [observation/work Work {:required true}])
  (:field [observation/text String {:required true}])
  (:field [observation/category String {:required true}]))
(define-entity OpenQuestion
  (:field [open-question/work Work {:required true}])
  (:field [open-question/text String {:required true}])
  (:field [open-question/state String {:required true}]))
(define-entity Checkpoint
  (:field [checkpoint/work Work {:required true}])
  (:field [checkpoint/revision Int {:required true}])
  (:field [checkpoint/next-step String {:required true}]))

(define-relation supports Decision Objective)
(define-relation governed-by Decision Constraint)
(define-relation supported-by Decision Evidence)
(define-relation supersedes Decision Decision)
(define-relation proposed-by Proposal Actor)
(define-relation authorized-by Decision Actor)
(define-relation confirms Decision Proposal)
(define-relation documented-by Observation Evidence)

(define-action record-observation
  (:input [id String {:required true}])
  (:input [work Work {:required true}])
  (:input [text String {:required true}])
  (:input [category String {:required true}])
  (:returns String)
  (:do (create Observation id
         {:observation/work work :observation/text text :observation/category category})))

(define-datalog-query objectives
  (:query {:find ["?objective" "?text"]
           :where [["?objective" ":objective/work" "?work"]
                   ["?objective" ":objective/text" "?text"]]}))
(define-datalog-query constraints
  (:query {:find ["?constraint" "?text"]
           :where [["?constraint" ":constraint/work" "?work"]
                   ["?constraint" ":constraint/text" "?text"]]}))
(define-datalog-query active-decisions
  (:query {:find ["?decision" "?text" "?objective" "?authorizer"]
           :where [["?decision" ":decision/work" "?work"]
                   ["?decision" ":decision/text" "?text"]
                   ["?support" ":supports/from" "?decision"]
                   ["?support" ":supports/to" "?objective"]
                   ["?authorization" ":authorized-by/from" "?decision"]
                   ["?authorization" ":authorized-by/to" "?authorizer"]
                   ["not" ["?edge" ":supersedes/to" "?decision"]]]}))
(define-datalog-query decision-evidence
  (:query {:find ["?decision" "?evidence" "?source"]
           :where [["?decision" ":decision/work" "?work"]
                   ["?support" ":supported-by/from" "?decision"]
                   ["?support" ":supported-by/to" "?evidence"]
                   ["?evidence" ":evidence/source" "?source"]]}))
(define-datalog-query unresolved-questions
  (:query {:find ["?question" "?text"]
           :where [["?question" ":open-question/work" "?work"]
                   ["?question" ":open-question/state" "open"]
                   ["?question" ":open-question/text" "?text"]]}))
(define-datalog-query checkpoints
  (:query {:find ["?checkpoint" "?revision" "?nextStep"]
           :where [["?checkpoint" ":checkpoint/work" "?work"]
                   ["?checkpoint" ":checkpoint/revision" "?revision"]
                   ["?checkpoint" ":checkpoint/next-step" "?nextStep"]]
           :orderBy [{:variable "?revision" :direction "desc"}
                     {:variable "?checkpoint" :direction "asc"}]}))
(define-datalog-query proposals
  (:query {:find ["?proposal" "?text" "?proposer"]
           :where [["?proposal" ":proposal/work" "?work"]
                   ["?proposal" ":proposal/text" "?text"]
                   ["?authorship" ":proposed-by/from" "?proposal"]
                   ["?authorship" ":proposed-by/to" "?proposer"]
                   ["not" ["?confirmation" ":confirms/to" "?proposal"]]]}))
(define-datalog-query observations
  (:query {:find ["?observation" "?text" "?category"]
           :where [["?observation" ":observation/work" "?work"]
                   ["?observation" ":observation/text" "?text"]
                   ["?observation" ":observation/category" "?category"]]}))
