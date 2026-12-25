import json, os, urllib.request
os.environ.update(AWS_REGION="us-east-1", AWS_DEFAULT_REGION="us-east-1", AWS_ACCESS_KEY_ID="test", AWS_SECRET_ACCESS_KEY="test")
import boto3
from botocore.exceptions import BotoCoreError, ClientError
print("boto3", boto3.__version__)
BASE = "http://127.0.0.1:3000"
def call(method, path, body=None):
    request = urllib.request.Request(BASE + path, json.dumps(body).encode() if body else None, {"Content-Type": "application/json"}, method=method)
    with urllib.request.urlopen(request) as answer: text = answer.read(); return json.loads(text) if text else None
def ses(): return boto3.client("sesv2").send_email(FromEmailAddress="a@example.com", Destination={"ToAddresses": ["b@example.com"]}, Content={"Simple": {"Subject": {"Data": "s"}, "Body": {"Text": {"Data": "t"}}}})
def sns(): return boto3.client("sns").publish(PhoneNumber="+12025550123", Message="Hi & bye")
ok = {"status_code": 200, "duration_ms": 0}; lost = {**ok, "fault": {"type": "accept_then_drop"}}
fail = lambda status: {"status_code": status, "duration_ms": 0}
for name, sequence, sends in (("lost reply, then a success", [lost, ok], 1), ("429, then a success", [fail(429), ok], 1),
                              ("503 six times", [fail(503)] * 6, 1), ("one send more than steps", [ok], 2)):
    for service, send in (("ses", ses), ("sns", sns)):
        run = call("POST", "/runs", {"sequence": sequence})["run_id"]
        os.environ["AWS_ENDPOINT_URL_SESV2" if service == "ses" else "AWS_ENDPOINT_URL_SNS"] = f"{BASE}/runs/{run}/providers/latest/{service}"
        for _ in range(sends):
            try:
                answer = send(); result = f"ok, id is the attempt's: {answer['MessageId'].startswith(run)}, repeats {answer['ResponseMetadata']['RetryAttempts']}"
            except ClientError as error: result = f"ClientError {error.response['Error']['Code']}: {error.response['Error']['Message']} | repeats {error.response['ResponseMetadata']['RetryAttempts']}"
            except BotoCoreError as error: result = f"{type(error).__name__}"
        print(f"{service}, {name}: {result} | list {[m['status'] for m in call('GET', f'/runs/{run}/messages')['messages']]}")
