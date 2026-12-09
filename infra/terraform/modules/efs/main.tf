# §7.4: one filesystem per environment, an access point per namespace (those
# arrive with the namespaces in Phase 2), mounted at ERSERVER_CONFIG_ROOT and
# ERSERVER_DROP_ROOT by the API, dispatcher, and every runner Job (§6.2).
# Elastic throughput; content is org YAML projections and CSV import drops.
# CSV drops are tenant data, so the filesystem gets its own CMK.

variable "name" {
  type = string
}

variable "vpc_id" {
  type = string
}

variable "vpc_cidr" {
  type = string
}

variable "subnet_ids" {
  type = list(string)
}

variable "browser_release_namespace" {
  description = "Namespace whose blue and green web releases share immutable browser assets."
  type        = string
}

resource "aws_kms_key" "this" {
  description             = "${var.name} EFS (config roots and CSV import drops)"
  enable_key_rotation     = true
  deletion_window_in_days = 30
}

resource "aws_kms_alias" "this" {
  name          = "alias/${var.name}-efs"
  target_key_id = aws_kms_key.this.key_id
}

resource "aws_efs_file_system" "this" {
  creation_token  = var.name
  encrypted       = true
  kms_key_id      = aws_kms_key.this.arn
  throughput_mode = "elastic"

  # A file untouched for 30 days moves to Infrequent Access ($0.016 vs $0.30
  # per GB-month) and comes back on its first read. Measured on 2026-12-05: dev
  # held 37.9 GB, 35.3 GB of it one perf tenant (`data/p3live`,
  # `drop/p3live-spill10m`) written on 2026-11-28/29, while prod held 1.9 MB.
  # Lifecycle only moves files of 128 KiB or more, so config YAML stays in
  # Standard and only bulk lake and drop files move.
  lifecycle_policy {
    transition_to_ia = "AFTER_30_DAYS"
  }
  lifecycle_policy {
    transition_to_primary_storage_class = "AFTER_1_ACCESS"
  }

  tags = { Name = var.name }

  lifecycle {
    prevent_destroy = true
  }
}

# Browser scripts are executable on the public site. Their archive lives
# outside the access-point roots mounted by tenant jobs and the dispatcher.
resource "aws_efs_access_point" "browser_assets" {
  file_system_id = aws_efs_file_system.this.id
  posix_user {
    uid = 1001
    gid = 1001
  }
  root_directory {
    path = "/browser-releases/${var.browser_release_namespace}"
    creation_info {
      owner_uid   = 1001
      owner_gid   = 1001
      permissions = "0750"
    }
  }
  tags = { Name = "${var.name}-browser-assets-${var.browser_release_namespace}" }
}

# "Backup is a checkbox, and ticking it is the decision" (§7.4): AWS Backup's
# default plan — daily, 35-day retention. The only bytes unique to EFS are CSV
# drops awaiting ingest; the org YAMLs are projections of the control-plane DB.
resource "aws_efs_backup_policy" "this" {
  file_system_id = aws_efs_file_system.this.id

  backup_policy {
    status = "ENABLED"
  }
}

resource "aws_security_group" "efs" {
  name_prefix = "${var.name}-efs-"
  description = "NFS from the VPC to ${var.name}"
  vpc_id      = var.vpc_id

  ingress {
    description = "NFS"
    from_port   = 2049
    to_port     = 2049
    protocol    = "tcp"
    cidr_blocks = [var.vpc_cidr]
  }

  tags = { Name = "${var.name}-efs" }
}

resource "aws_efs_mount_target" "this" {
  count = length(var.subnet_ids)

  file_system_id  = aws_efs_file_system.this.id
  subnet_id       = var.subnet_ids[count.index]
  security_groups = [aws_security_group.efs.id]
}

output "file_system_id" {
  value = aws_efs_file_system.this.id
}

output "security_group_id" {
  value = aws_security_group.efs.id
}
