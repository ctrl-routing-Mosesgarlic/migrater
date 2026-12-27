
/*!40101 SET @OLD_CHARACTER_SET_CLIENT=@@CHARACTER_SET_CLIENT */;
/*!40101 SET @OLD_CHARACTER_SET_RESULTS=@@CHARACTER_SET_RESULTS */;
/*!40101 SET @OLD_COLLATION_CONNECTION=@@COLLATION_CONNECTION */;
/*!50503 SET NAMES utf8mb4 */;
/*!40103 SET @OLD_TIME_ZONE=@@TIME_ZONE */;
/*!40103 SET TIME_ZONE='+00:00' */;
/*!40014 SET @OLD_UNIQUE_CHECKS=@@UNIQUE_CHECKS, UNIQUE_CHECKS=0 */;
/*!40014 SET @OLD_FOREIGN_KEY_CHECKS=@@FOREIGN_KEY_CHECKS, FOREIGN_KEY_CHECKS=0 */;
/*!40101 SET @OLD_SQL_MODE=@@SQL_MODE, SQL_MODE='NO_AUTO_VALUE_ON_ZERO' */;
/*!40111 SET @OLD_SQL_NOTES=@@SQL_NOTES, SQL_NOTES=0 */;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!50503 SET character_set_client = utf8mb4 */;
CREATE TABLE `_migrater_history` (
  `project` varchar(63) NOT NULL,
  `version` bigint NOT NULL,
  `name` varchar(63) NOT NULL,
  `checksum` char(74) NOT NULL,
  `down_checksum` char(74) NOT NULL,
  `batch` bigint NOT NULL,
  `ordinal` bigint NOT NULL,
  `applied_at` datetime(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
  `duration_ms` bigint NOT NULL,
  `run_id` varchar(64) NOT NULL,
  `tool_version` varchar(32) NOT NULL,
  PRIMARY KEY (`project`,`version`),
  UNIQUE KEY `project` (`project`,`name`),
  UNIQUE KEY `project_2` (`project`,`ordinal`),
  CONSTRAINT `_migrater_history_chk_1` CHECK ((`version` between 19700101000000 and 99991231235959)),
  CONSTRAINT `_migrater_history_chk_2` CHECK ((`checksum` like _utf8mb4'sha256:v1:%')),
  CONSTRAINT `_migrater_history_chk_3` CHECK ((`down_checksum` like _utf8mb4'sha256:v1:%')),
  CONSTRAINT `_migrater_history_chk_4` CHECK ((`batch` > 0)),
  CONSTRAINT `_migrater_history_chk_5` CHECK ((`ordinal` > 0)),
  CONSTRAINT `_migrater_history_chk_6` CHECK ((`duration_ms` >= 0))
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

INSERT INTO `_migrater_history` VALUES ('upgrade',20260101000100,'users','sha256:v1:87acad5cfcf33639e02b54dd12299e3ea833abe8f1f98faf2023a14316beb368','sha256:v1:ee0a6e51e1cdadaeac8e0d041638230b22e0b34914115e28c1112a3e309e10d5',1,1,'2026-12-27 00:18:51.845565',17,'01a2b4dd4c5e-00125d70-00000003','0.1.1'),('upgrade',20260101000200,'notes','sha256:v1:8adc22450d73f6ab70eb1f3be0e9e1b26e3d7bf0408294460e29a5c01bff20bf','sha256:v1:0fd26d7ac8fa0ee4523b6e997f58569ebef1de98df9a9ac500b78265dd43c0a1',1,2,'2026-12-27 00:18:51.882282',27,'01a2b4dd4c5e-00125d70-00000003','0.1.1'),('upgrade',20260101000300,'wider','sha256:v1:032c5cc97e903224949c3816a8cb356590dbf6ec5f966f2824c382eb0fc3c0ed','sha256:v1:83f1e7ec75a09f54283765350333fb7b05ec59b0498a3faf0d0e71812c33da42',1,3,'2026-12-27 00:18:51.915480',28,'01a2b4dd4c5e-00125d70-00000003','0.1.1');
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!50503 SET character_set_client = utf8mb4 */;
CREATE TABLE `_migrater_journal` (
  `id` bigint NOT NULL AUTO_INCREMENT,
  `run_id` varchar(64) NOT NULL,
  `project` varchar(63) NOT NULL,
  `version` bigint NOT NULL,
  `direction` varchar(16) NOT NULL,
  `step` int NOT NULL,
  `phase` varchar(16) NOT NULL,
  `result` varchar(16) DEFAULT NULL,
  `at` datetime(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
  `detail` text,
  `seal` char(64) CHARACTER SET ascii COLLATE ascii_bin GENERATED ALWAYS AS (sha2(concat_ws(_utf8mb4'|',`run_id`,`project`,`version`,`direction`,`step`,`phase`,coalesce(`result`,_utf8mb4''),`at`,coalesce(`detail`,_utf8mb4'')),256)) STORED NOT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `project` (`project`,`run_id`,`version`,`direction`,`step`,`phase`),
  UNIQUE KEY `_migrater_journal_seal` (`id`,`seal`),
  CONSTRAINT `_migrater_journal_chk_1` CHECK ((`direction` in (_utf8mb4'up',_utf8mb4'down',_utf8mb4'recover',_utf8mb4'baseline',_utf8mb4'fresh',_utf8mb4'seed'))),
  CONSTRAINT `_migrater_journal_chk_2` CHECK ((`step` > 0)),
  CONSTRAINT `_migrater_journal_chk_3` CHECK ((`phase` in (_utf8mb4'intent',_utf8mb4'outcome'))),
  CONSTRAINT `_migrater_journal_chk_4` CHECK ((((`phase` = _utf8mb4'intent') and (`result` is null)) or ((`phase` = _utf8mb4'outcome') and (`result` is not null) and (`result` in (_utf8mb4'ok',_utf8mb4'failed',_utf8mb4'ambiguous')))))
) ENGINE=InnoDB AUTO_INCREMENT=9 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

INSERT INTO `_migrater_journal` (`id`, `run_id`, `project`, `version`, `direction`, `step`, `phase`, `result`, `at`, `detail`) VALUES (1,'01a2b4dd4c5e-00125d70-00000003','upgrade',20260101000100,'up',1,'intent',NULL,'2026-12-27 00:18:51.826378','create_table (operation 1)'),(2,'01a2b4dd4c5e-00125d70-00000003','upgrade',20260101000100,'up',1,'outcome','ok','2026-12-27 00:18:51.851577','create_table (operation 1)'),(3,'01a2b4dd4c5e-00125d70-00000003','upgrade',20260101000200,'up',1,'intent',NULL,'2026-12-27 00:18:51.854592','sql (operation 1)'),(4,'01a2b4dd4c5e-00125d70-00000003','upgrade',20260101000200,'up',2,'intent',NULL,'2026-12-27 00:18:51.872951','sql (operation 1)'),(5,'01a2b4dd4c5e-00125d70-00000003','upgrade',20260101000200,'up',1,'outcome','ok','2026-12-27 00:18:51.873728','sql (operation 1)'),(6,'01a2b4dd4c5e-00125d70-00000003','upgrade',20260101000200,'up',2,'outcome','ok','2026-12-27 00:18:51.883079','sql (operation 1)'),(7,'01a2b4dd4c5e-00125d70-00000003','upgrade',20260101000300,'up',1,'intent',NULL,'2026-12-27 00:18:51.886170','add_column (operation 1)'),(8,'01a2b4dd4c5e-00125d70-00000003','upgrade',20260101000300,'up',1,'outcome','ok','2026-12-27 00:18:51.915915','add_column (operation 1)');
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!50503 SET character_set_client = utf8mb4 */;
CREATE TABLE `_migrater_journal_seals` (
  `journal_id` bigint NOT NULL,
  `seal` char(64) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
  PRIMARY KEY (`journal_id`),
  KEY `journal_id` (`journal_id`,`seal`),
  CONSTRAINT `_migrater_journal_seals_ibfk_1` FOREIGN KEY (`journal_id`, `seal`) REFERENCES `_migrater_journal` (`id`, `seal`) ON DELETE RESTRICT ON UPDATE RESTRICT
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

INSERT INTO `_migrater_journal_seals` VALUES (1,'d5ec5bdae5c6c5be40330bf8853ee0d8eda95c9b9a8056bcb6e9208835e75f0f'),(2,'36d74549818239b864b8ab8dbf601799b6649916e9f9c836e7690d02008b7590'),(3,'4336c5f6fe80ddb3742e9a1fac433b8723a75f382d079f280e0084a75ca6d8be'),(4,'6e43e65c9ffd148f4d2085a670e78cefce3c59e73cdea7d87252fae72b84cf68'),(5,'c1f42f07b9c2c3eeda7ff590b3881f5114f35d331aa0a1e13a40f09efdae66ef'),(6,'d1f12382983a1da216316807c0fa5620d9661b7cea41ab6e901d3acb581d32fc'),(7,'63827cbd49c56b0eef157b0189a807226a003117e68f88f3d5ee68d52815d1fa'),(8,'361d9997ac403c14207a1e4a65ae6b3a463f31695f0504a6616b34b2767e3f93');
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!50503 SET character_set_client = utf8mb4 */;
CREATE TABLE `_migrater_lock` (
  `project` varchar(63) NOT NULL,
  `owner` varchar(64) NOT NULL,
  `token` bigint NOT NULL,
  `expires_at` datetime(6) NOT NULL,
  PRIMARY KEY (`project`),
  CONSTRAINT `_migrater_lock_chk_1` CHECK ((`token` > 0))
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!50503 SET character_set_client = utf8mb4 */;
CREATE TABLE `_migrater_meta` (
  `internal_version` int NOT NULL,
  `applied_at` datetime(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
  PRIMARY KEY (`internal_version`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

INSERT INTO `_migrater_meta` VALUES (1,'2026-12-27 00:18:51.728359'),(2,'2026-12-27 00:18:51.811587');
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!50503 SET character_set_client = utf8mb4 */;
CREATE TABLE `_migrater_objects` (
  `project` varchar(63) NOT NULL,
  `kind` varchar(16) NOT NULL,
  `schema_name` varchar(63) NOT NULL,
  `object_name` varchar(63) NOT NULL,
  `created_by_version` bigint NOT NULL,
  PRIMARY KEY (`kind`,`schema_name`,`object_name`),
  KEY `project` (`project`,`created_by_version`),
  CONSTRAINT `_migrater_objects_ibfk_1` FOREIGN KEY (`project`, `created_by_version`) REFERENCES `_migrater_history` (`project`, `version`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

INSERT INTO `_migrater_objects` VALUES ('upgrade','table','gen_fixture','users',20260101000100),('upgrade','table','gen_fixture','notes',20260101000200);
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!50503 SET character_set_client = utf8mb4 */;
CREATE TABLE `_migrater_seeds` (
  `project` varchar(63) NOT NULL,
  `name` varchar(63) NOT NULL,
  `checksum` char(74) NOT NULL,
  `applied_at` datetime(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
  `run_count` bigint NOT NULL,
  PRIMARY KEY (`project`,`name`),
  CONSTRAINT `_migrater_seeds_chk_1` CHECK ((`run_count` > 0))
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!50503 SET character_set_client = utf8mb4 */;
CREATE TABLE `notes` (
  `id` int NOT NULL,
  `body` varchar(20) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

INSERT INTO `notes` VALUES (1,'é');
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!50503 SET character_set_client = utf8mb4 */;
CREATE TABLE `users` (
  `id` bigint NOT NULL AUTO_INCREMENT,
  `email` varchar(80) NOT NULL,
  `phone` varchar(20) DEFAULT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `email` (`email`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

/*!40103 SET TIME_ZONE=@OLD_TIME_ZONE */;

/*!40101 SET SQL_MODE=@OLD_SQL_MODE */;
/*!40014 SET FOREIGN_KEY_CHECKS=@OLD_FOREIGN_KEY_CHECKS */;
/*!40014 SET UNIQUE_CHECKS=@OLD_UNIQUE_CHECKS */;
/*!40101 SET CHARACTER_SET_CLIENT=@OLD_CHARACTER_SET_CLIENT */;
/*!40101 SET CHARACTER_SET_RESULTS=@OLD_CHARACTER_SET_RESULTS */;
/*!40101 SET COLLATION_CONNECTION=@OLD_COLLATION_CONNECTION */;
/*!40111 SET SQL_NOTES=@OLD_SQL_NOTES */;

