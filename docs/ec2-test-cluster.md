# Hướng dẫn dựng cụm Test KubeGuard trên AWS EC2 (k3s)

Tài liệu này hướng dẫn nhanh cách dựng một cụm Kubernetes (`k3s`) đơn node trên AWS EC2 Free Tier (ví dụ region `ap-southeast-2` - Sydney) để kiểm thử KubeGuard khi deploy version mới.

---

## 1. Chuẩn bị

- Đã cài `aws` CLI và cấu hình credentials (`aws sts get-caller-identity` chạy thành công).
- Code mới nhất đã được push lên `main` (hoặc tag `v*`) và GitHub Actions đã build xong multi-arch image tại `ghcr.io/kien-devops/kubeguard:latest`.

Thiết lập biến dùng chung (chỉnh `REGION` nếu bạn dùng region khác):

```bash
export REGION="ap-southeast-2"
export VPC_ID=$(aws ec2 describe-vpcs --region "$REGION" --filters "Name=isDefault,Values=true" --query "Vpcs[0].VpcId" --output text)
export AMI_ID=$(aws ec2 describe-images --region "$REGION" --owners 099720109477 \
  --filters "Name=name,Values=ubuntu/images/hvm-ssd-gp3/ubuntu-noble-24.04-amd64-server-*" "Name=state,Values=available" \
  --query "sort_by(Images, &CreationDate)[-1].ImageId" --output text)
```

---

## 2. Tạo Security Group (mở NodePort `30080` và SSH `22`)

Nếu chưa có Security Group `kubeguard-test-sg`:

```bash
export SG_ID=$(aws ec2 create-security-group \
  --region "$REGION" \
  --group-name kubeguard-test-sg \
  --description "KubeGuard k3s test cluster UI and SSH" \
  --vpc-id "$VPC_ID" \
  --query "GroupId" --output text)

aws ec2 authorize-security-group-ingress \
  --region "$REGION" \
  --group-id "$SG_ID" \
  --ip-permissions '[
    {"IpProtocol":"tcp","FromPort":30080,"ToPort":30080,"IpRanges":[{"CidrIp":"<YOUR_PUBLIC_IP>/32","Description":"KubeGuard UI"}]},
    {"IpProtocol":"tcp","FromPort":22,"ToPort":22,"IpRanges":[{"CidrIp":"<YOUR_PUBLIC_IP>/32","Description":"SSH"}]}
  ]'
```

*(Nếu `kubeguard-test-sg` đã tồn tại, lấy lại ID bằng `describe-security-groups`.)*

---

## 3. Tạo file `user-data.sh` cài `k3s` & deploy KubeGuard

Lưu ý: Khi apply `deploy/install.yaml` lần đầu trên cluster trống, cần chờ 4 CRD (`systemmonitors.kubeguard.io`, `systemerrors.kubeguard.io`, `incidents.kubeguard.io`, `remediationruns.kubeguard.io`) ở trạng thái `Established` rồi apply lại để `SystemMonitor` CR không bị lỗi race condition discovery.

```bash
cat <<'EOF' > /tmp/kubeguard-userdata.sh
#!/bin/bash
set -euxo pipefail

exec > >(tee /var/log/kubeguard-bootstrap.log) 2>&1

export DEBIAN_FRONTEND=noninteractive
apt-get update -y
apt-get install -y curl ca-certificates

# Cài k3s (tắt traefik để tiết kiệm RAM trên t3.small)
curl -sfL https://get.k3s.io | INSTALL_K3S_EXEC="--disable=traefik" sh -
export KUBECONFIG=/etc/rancher/k3s/k3s.yaml

for i in $(seq 1 30); do
  if kubectl get nodes 2>/dev/null | grep -q " Ready"; then
    break
  fi
  sleep 5
done

# Cài CRDs + RBAC + Deployment, chờ CRD sẵn sàng rồi apply lại SystemMonitor CR
kubectl apply -f https://raw.githubusercontent.com/Kien-devops/kubeguard/main/deploy/install.yaml || true
kubectl wait --for=condition=Established crd/systemmonitors.kubeguard.io crd/systemerrors.kubeguard.io crd/incidents.kubeguard.io crd/remediationruns.kubeguard.io --timeout=60s
kubectl apply -f https://raw.githubusercontent.com/Kien-devops/kubeguard/main/deploy/install.yaml

# Expose Service qua NodePort 30080 và dùng imagePullPolicy=Always cho tag :latest
kubectl -n kubeguard-system patch svc kubeguard \
  --type='json' \
  -p='[{"op":"replace","path":"/spec/type","value":"NodePort"},{"op":"replace","path":"/spec/ports/0/nodePort","value":30080}]'

kubectl -n kubeguard-system patch deployment kubeguard \
  --type='json' \
  -p='[{"op":"replace","path":"/spec/template/spec/containers/0/imagePullPolicy","value":"Always"}]'

kubectl -n kubeguard-system rollout status deployment/kubeguard --timeout=240s
EOF
```

---

## 4. Khởi chạy EC2 `t3.small` (Free Tier)

```bash
export INSTANCE_ID=$(aws ec2 run-instances \
  --region "$REGION" \
  --image-id "$AMI_ID" \
  --instance-type t3.small \
  --security-group-ids "$SG_ID" \
  --block-device-mappings '[{"DeviceName":"/dev/sda1","Ebs":{"VolumeSize":20,"VolumeType":"gp3"}}]' \
  --user-data file:///tmp/kubeguard-userdata.sh \
  --tag-specifications 'ResourceType=instance,Tags=[{Key=Name,Value=kubeguard-test-k3s}]' \
  --query "Instances[0].InstanceId" --output text)

aws ec2 wait instance-running --region "$REGION" --instance-ids "$INSTANCE_ID"

export PUBLIC_IP=$(aws ec2 describe-instances \
  --region "$REGION" \
  --instance-ids "$INSTANCE_ID" \
  --query "Reservations[0].Instances[0].PublicIpAddress" --output text)

echo "KubeGuard UI: http://${PUBLIC_IP}:30080"
```

Chờ khoảng 60–90 giây rồi kiểm tra:

```bash
curl -sf "http://${PUBLIC_IP}:30080/healthz"
curl -sf "http://${PUBLIC_IP}:30080/api/status"
```

---

## 5. Rollout khi deploy version mới

Khi bạn vừa push code mới và CI/CD build xong image `ghcr.io/kien-devops/kubeguard:latest`:

```bash
export AZ=$(aws ec2 describe-instances --region "$REGION" --instance-ids "$INSTANCE_ID" \
  --query "Reservations[0].Instances[0].Placement.AvailabilityZone" --output text)

ssh-keygen -t ed25519 -N "" -f /tmp/ec2_temp_key -q <<< y
aws ec2-instance-connect send-ssh-public-key \
  --region "$REGION" \
  --instance-id "$INSTANCE_ID" \
  --availability-zone "$AZ" \
  --instance-os-user ubuntu \
  --ssh-public-key file:///tmp/ec2_temp_key.pub

ssh -o StrictHostKeyChecking=no -i /tmp/ec2_temp_key ubuntu@"$PUBLIC_IP" \
  "sudo kubectl apply -f https://raw.githubusercontent.com/Kien-devops/kubeguard/main/deploy/install.yaml && \
   sudo kubectl -n kubeguard-system rollout restart deployment/kubeguard && \
   sudo kubectl -n kubeguard-system rollout status deployment/kubeguard --timeout=180s"
```

---

## 6. Tạo lỗi giả lập để test CRD & UI

Trên node EC2 (qua SSH):

```bash
# Tạo pod CrashLoopBackOff mẫu
cat <<'EOF' | sudo kubectl apply -f -
apiVersion: v1
kind: Pod
metadata:
  name: kubeguard-fault-demo
  namespace: default
spec:
  containers:
    - name: app
      image: busybox:1.36
      command: ["sh", "-c", "echo 'FATAL: simulated database ECONNREFUSED'; exit 1"]
EOF

# Kiểm tra SystemError CR đã được KubeGuard tạo tự động
sudo kubectl get systemerrors -A
```

Hoặc dùng script có sẵn trong repo: `./scripts/test-faults.sh` (và `./scripts/test-faults.sh --cleanup` để dọn).

---

## 7. Dọn dẹp tài nguyên AWS sau khi test

```bash
aws ec2 terminate-instances --region "$REGION" --instance-ids "$INSTANCE_ID"
aws ec2 wait instance-terminated --region "$REGION" --instance-ids "$INSTANCE_ID"
aws ec2 delete-security-group --region "$REGION" --group-id "$SG_ID"
```
