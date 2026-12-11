(define-entity DeliveryRisk
  (:field [delivery-risk/work Work {:required true}])
  (:field [delivery-risk/summary String {:required true}]))

(define-relation derived-from DeliveryRisk Observation)
(define-relation substantiated-by DeliveryRisk Evidence)

(define-datalog-query delivery-risks
  (:query {:find ["?risk" "?summary" "?observation" "?evidence" "?source"]
           :where [["?risk" ":delivery-risk/work" "?work"]
                   ["?risk" ":delivery-risk/summary" "?summary"]
                   ["?origin" ":derived-from/from" "?risk"]
                   ["?origin" ":derived-from/to" "?observation"]
                   ["?support" ":substantiated-by/from" "?risk"]
                   ["?support" ":substantiated-by/to" "?evidence"]
                   ["?evidence" ":evidence/source" "?source"]]}))
