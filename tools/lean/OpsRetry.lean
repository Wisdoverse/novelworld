import Init

namespace OpsRetry

inductive Operation where
  | chat | streamSetup | embedding
  deriving DecidableEq

def operationLabel : Operation → String
  | .chat => "chat"
  | .streamSetup => "stream_setup"
  | .embedding => "embedding"

structure TransportFacts where
  timeout : Bool
  connect : Bool

structure ErrorFacts where
  apiStatus : Option Nat
  transport : Option TransportFacts
  invalidJson : Bool

def providerKind (status : Nat) : String :=
  if status = 429 then "rate_limited"
  else if status ≥ 500 then "provider_error"
  else "rejected"

def errorKind (facts : ErrorFacts) : String :=
  match facts.apiStatus, facts.transport with
  | some status, _ => providerKind status
  | none, some transport =>
    if transport.timeout then "transport_timeout"
    else if transport.connect then "transport_connect"
    else "transport_error"
  | none, none => if facts.invalidJson then "invalid_response_json" else "client_error"

structure RetryContext where
  operation : Operation
  retryStatus : Nat
  retryAttempt : Nat

structure Fields where
  message : String
  operation : String
  retryStatus : Nat
  retryAttempt : Nat
  maxRetries : Nat
  errorKind : String
  deriving DecidableEq

def warning (context : RetryContext) (facts : ErrorFacts) (_ : List UInt8) : Fields :=
  ⟨"LLM request retrying", operationLabel context.operation,
   context.retryStatus, context.retryAttempt, 3, errorKind facts⟩

theorem private_bytes_do_not_change_warning (context : RetryContext) (facts : ErrorFacts)
    (first second : List UInt8) : warning context facts first = warning context facts second :=
  rfl

theorem typed_provider_status_controls_classification (context : RetryContext)
    (status : Nat) (transport : Option TransportFacts) (json : Bool) (bytes : List UInt8) :
    (warning context ⟨some status, transport, json⟩ bytes).errorKind =
      (if status = 429 then "rate_limited" else if status ≥ 500 then "provider_error" else "rejected") :=
  rfl

theorem transport_timeout_precedes_connect (context : RetryContext) (connect json : Bool)
    (bytes : List UInt8) :
    (warning context ⟨none, some ⟨true, connect⟩, json⟩ bytes).errorKind = "transport_timeout" :=
  rfl

theorem retry_context_stays_exact (context : RetryContext) (facts : ErrorFacts) (bytes : List UInt8) :
    (warning context facts bytes).retryStatus = context.retryStatus ∧
    (warning context facts bytes).retryAttempt = context.retryAttempt ∧
    (warning context facts bytes).maxRetries = 3 :=
  ⟨rfl, rfl, rfl⟩

example : (warning ⟨.chat, 500, 2⟩ ⟨some 429, none, true⟩ [1]).errorKind =
    "rate_limited" := by decide
example : (errorKind ⟨none, some ⟨false, true⟩, true⟩, errorKind ⟨none, none, true⟩,
    errorKind ⟨none, none, false⟩) =
    ("transport_connect", "invalid_response_json", "client_error") := by decide

end OpsRetry
