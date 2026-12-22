#!/usr/bin/env bash
# One-time Google Cloud setup for .github/workflows/play.yml: a service account
# that only this repository's `google-play` environment can act as, with no key
# file anywhere. Run it where gcloud is signed in (Google Cloud Shell works):
#
#   bash play-setup.sh <google-cloud-project-id>
#
# Safe to run again. It prints what to put in GitHub and Play Console.
set -euo pipefail

project="${1:?usage: play-setup.sh <google-cloud-project-id>}"
repo="morewebs/RMA"
account="play-publisher"
pool="github"
provider="github-rma" # Google wants 4 to 32 characters.
email="$account@$project.iam.gserviceaccount.com"

gcloud services enable --project "$project" \
  androidpublisher.googleapis.com iamcredentials.googleapis.com sts.googleapis.com iam.googleapis.com

# Owner alone cannot create a sign-in pool. If the pool step below is still
# refused, the grant has not reached it yet: wait a minute and run this again.
caller="$(gcloud config get-value account 2>/dev/null)"
kind=user
case "$caller" in *.gserviceaccount.com) kind=serviceAccount ;; esac
gcloud projects add-iam-policy-binding "$project" --condition None \
  --member "$kind:$caller" \
  --role roles/iam.workloadIdentityPoolAdmin >/dev/null ||
  echo "Could not grant $caller the pool admin role; carrying on in case it already has it." >&2

gcloud iam service-accounts describe "$email" --project "$project" >/dev/null 2>&1 ||
  gcloud iam service-accounts create "$account" --project "$project" --display-name "Google Play publisher"

gcloud iam workload-identity-pools describe "$pool" --project "$project" --location global >/dev/null 2>&1 ||
  gcloud iam workload-identity-pools create "$pool" --project "$project" --location global

# Created or brought up to date, so a provider left from before cannot be wider.
verb=create-oidc
gcloud iam workload-identity-pools providers describe "$provider" \
  --project "$project" --location global --workload-identity-pool "$pool" >/dev/null 2>&1 && verb=update-oidc
gcloud iam workload-identity-pools providers "$verb" "$provider" \
  --project "$project" --location global --workload-identity-pool "$pool" \
  --issuer-uri "https://token.actions.githubusercontent.com" \
  --attribute-mapping "google.subject=assertion.sub,attribute.publisher=assertion.repository+':'+assertion.environment" \
  --attribute-condition "assertion.repository == '$repo' && assertion.environment == 'google-play'"

pool_name="$(gcloud iam workload-identity-pools describe "$pool" --project "$project" --location global --format 'value(name)')"

gcloud iam service-accounts add-iam-policy-binding "$email" --project "$project" \
  --role roles/iam.workloadIdentityUser \
  --member "principalSet://iam.googleapis.com/$pool_name/attribute.publisher/$repo:google-play" >/dev/null

cat <<EOF

Done. Two things left.

1. Play Console > Users and permissions > Invite new users
   Email: $email
   App permissions (RMA only): "Release apps to testing tracks" and
   "Release to production, exclude devices, and use Play App Signing"

2. In GitHub:
   gh variable set GCP_SERVICE_ACCOUNT --env google-play -R $repo --body "$email"
   gh variable set GCP_WORKLOAD_IDENTITY_PROVIDER --env google-play -R $repo --body "$pool_name/providers/$provider"
EOF
